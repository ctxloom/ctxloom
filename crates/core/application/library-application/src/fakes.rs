//! In-memory ports for the application's tests: bundles as files, config
//! layers as text, a PATH of named programs, and (S2) the write side's ports:
//! the user's files, the scaffold, an editor, and a companion probe. One
//! [`Mem`] holds the state of them all, so a test can see what a command left
//! and how many times it wrote.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use coded_diagnostic::{code, Arg, Diagnostic};
use ctxloom_ports::{
    Change, CompanionLoadout, CompanionProbe, ConfigFiles, ContentRepo, Editor, EditorCommand,
    Failure, LayerText, ProbeSite, Put, Scaffold, Scope, Source, TreeFiles, UserFiles,
};

/// The scope `Mem::config` is asked for.
pub use ctxloom_ports::Scope as ConfigScope;

use client_args::Flags;

use crate::{Library, WritePorts};

/// A failure of a fake port.
#[derive(Debug)]
pub struct FakeFailure(pub String);

impl fmt::Display for FakeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Diagnostic for FakeFailure {
    fn code(&self) -> &str {
        code!("fake")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("ext_err_txt", self.0.as_str().into())]
    }
}

fn fail<T>(text: &str) -> Result<T, Failure> {
    Err(Box::new(FakeFailure(text.to_string())))
}

#[derive(Clone, Default)]
struct File {
    bytes: Vec<u8>,
    exec: bool,
}

type Editing = Box<dyn FnMut(&str, &str) -> Result<String, String> + Send>;

struct State {
    root: bool,
    home_only: bool,
    /// Bundle name to its tree.
    trees: BTreeMap<String, BTreeMap<String, File>>,
    /// Bundle directories claimed and so far empty.
    claimed: BTreeSet<String>,
    layers: Vec<LayerText>,
    project: Option<usize>,
    home: Option<usize>,
    user: BTreeMap<String, File>,
    scaffold: BTreeMap<String, File>,
    /// The scaffold's directory is not there yet (step 10c U6).
    fresh: bool,
    /// Every mutating call, in order.
    log: Vec<String>,
    editor: Option<Editing>,
    /// What each companion's program answers, by program; one not listed
    /// is there and offers no loadout.
    companions: BTreeMap<String, CompanionLoadout>,
    /// The programs asked for their loadout, in order, each with the site
    /// it was asked at.
    asked: Vec<(String, ProbeSite)>,
    edits: Vec<(String, String)>,
    opened: Vec<String>,
    refuse_apply: Option<String>,
    /// The project's `.env`, when it has one.
    dotenv: Option<String>,
    /// The secret files there are, by path as written, and the paths asked.
    secrets: BTreeMap<String, String>,
    secrets_asked: Vec<String>,
    /// The MCP secrets overlay, by server.
    overlays: BTreeMap<String, String>,
    /// The overlays (`<bundle>/<server>`) whose file others can read.
    loose: Vec<String>,
    /// The overlays (`<bundle>/<server>`) whose read fails.
    unreadable: Vec<String>,
}

/// The whole world of the fakes.
pub struct Mem {
    state: Mutex<State>,
}

fn tree_of(files: &[(&str, &str)]) -> BTreeMap<String, File> {
    files
        .iter()
        .map(|(path, text)| {
            (
                (*path).to_string(),
                File {
                    bytes: text.as_bytes().to_vec(),
                    exec: false,
                },
            )
        })
        .collect()
}

/// The fake keys its files by `/`-separated text; a path a use case joined
/// on a Windows host may carry `\`, which is the same place.
fn slashed(path: &str) -> String {
    path.replace('\\', "/")
}

impl Mem {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("the fake's lock")
    }

    /// Put a user file (as typed) in place.
    pub fn put_user(&self, path: &str, bytes: &[u8], exec: bool) {
        self.lock().user.insert(
            slashed(path),
            File {
                bytes: bytes.to_vec(),
                exec,
            },
        );
    }

    /// A user file's text.
    pub fn user_text(&self, path: &str) -> Option<String> {
        let path = &slashed(path);
        self.lock()
            .user
            .get(path)
            .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
    }

    /// A user file's bytes and exec bit.
    pub fn user_file(&self, path: &str) -> Option<(Vec<u8>, bool)> {
        let path = &slashed(path);
        self.lock()
            .user
            .get(path)
            .map(|f| (f.bytes.clone(), f.exec))
    }

    /// The paths of the user's files.
    pub fn user_paths(&self) -> Vec<String> {
        self.lock().user.keys().cloned().collect()
    }

    /// Put a bundle's file (as typed) in place, as another writer would.
    pub fn put(&self, bundle: &str, path: &str, text: &str) {
        self.lock()
            .trees
            .entry(bundle.to_string())
            .or_default()
            .insert(
                path.to_string(),
                File {
                    bytes: text.as_bytes().to_vec(),
                    exec: false,
                },
            );
    }

    /// A bundle's file's text.
    pub fn text(&self, bundle: &str, path: &str) -> Option<String> {
        self.lock()
            .trees
            .get(bundle)
            .and_then(|t| t.get(path))
            .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
    }

    /// A bundle's file's bytes and exec bit.
    pub fn file(&self, bundle: &str, path: &str) -> Option<(Vec<u8>, bool)> {
        self.lock()
            .trees
            .get(bundle)
            .and_then(|t| t.get(path))
            .map(|f| (f.bytes.clone(), f.exec))
    }

    /// The paths of a bundle's files, sorted.
    pub fn paths(&self, bundle: &str) -> Vec<String> {
        self.lock()
            .trees
            .get(bundle)
            .map(|t| t.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Whether the bundle is there (files or claimed).
    pub fn has_bundle(&self, name: &str) -> bool {
        let state = self.lock();
        state.trees.contains_key(name) || state.claimed.contains(name)
    }

    /// The text of a config scope's file.
    pub fn config(&self, scope: Scope) -> Option<String> {
        let state = self.lock();
        let at = match scope {
            Scope::Project => state.project,
            Scope::Home => state.home,
        }?;
        Some(state.layers[at].text.clone())
    }

    /// Put a config scope's text in place.
    pub fn set_config(&self, scope: Scope, text: &str) {
        let mut state = self.lock();
        set_layer(&mut state, scope, text);
    }

    /// A scaffold file's text.
    pub fn scaffold_text(&self, rel: &str) -> Option<String> {
        self.lock()
            .scaffold
            .get(rel)
            .map(|f| String::from_utf8_lossy(&f.bytes).into_owned())
    }

    /// The scaffold's paths.
    pub fn scaffold_paths(&self) -> Vec<String> {
        self.lock().scaffold.keys().cloned().collect()
    }

    /// Every mutating call so far, in order.
    /// The secret files that were asked for, in order.
    pub fn secrets_asked(&self) -> Vec<String> {
        self.lock().secrets_asked.clone()
    }

    pub fn log(&self) -> Vec<String> {
        self.lock().log.clone()
    }

    /// How many mutating calls were made.
    pub fn writes(&self) -> usize {
        self.lock().log.len()
    }

    /// What the editor is asked to do: file name and content in, content out
    /// (or why it failed).
    pub fn set_editor(
        &self,
        edit: impl FnMut(&str, &str) -> Result<String, String> + Send + 'static,
    ) {
        self.lock().editor = Some(Box::new(edit));
    }

    /// The companion `name`'s program answers `loadout` from now on.
    pub fn set_companion_loadout(&self, name: &str, loadout: &str) {
        self.set_companion(name, CompanionLoadout::Loaded(loadout.to_string()));
    }

    /// What the companion `name`'s program answers from now on.
    pub fn set_companion(&self, name: &str, answer: CompanionLoadout) {
        self.lock()
            .companions
            .insert(library::companion::program(name), answer);
    }

    /// The (file name, content) pairs the editor was given.
    pub fn edits(&self) -> Vec<(String, String)> {
        self.lock().edits.clone()
    }

    /// The paths the editor was opened on.
    pub fn opened(&self) -> Vec<String> {
        self.lock().opened.clone()
    }

    /// Give a file of a bundle the execute bit, as the disk would.
    pub fn set_exec_for_test(&self, bundle: &str, path: &str) {
        if let Some(file) = self
            .lock()
            .trees
            .get_mut(bundle)
            .and_then(|t| t.get_mut(path))
        {
            file.exec = true;
        }
    }

    /// A file of the scaffold already there.
    /// The scaffold's directory not there yet: a first init's (step 10c U6).
    pub fn set_fresh_for_test(&self) {
        self.lock().fresh = true;
    }

    pub fn set_scaffold_for_test(&self, rel: &str, text: &str) {
        self.lock().scaffold.insert(
            rel.to_string(),
            File {
                bytes: text.as_bytes().to_vec(),
                exec: false,
            },
        );
    }

    /// Make the next `apply` fail with this text.
    pub fn refuse_apply(&self, text: &str) {
        self.lock().refuse_apply = Some(text.to_string());
    }
}

fn set_layer(state: &mut State, scope: Scope, text: &str) {
    let existing = match scope {
        Scope::Project => state.project,
        Scope::Home => state.home,
    };
    if let Some(at) = existing {
        state.layers[at].text = text.to_string();
        return;
    }
    match scope {
        Scope::Project => {
            state.layers.push(LayerText {
                path: "/p/.ctxloom/config.yaml".to_string(),
                text: text.to_string(),
            });
            state.project = Some(state.layers.len() - 1);
        }
        Scope::Home => {
            state.layers.insert(
                0,
                LayerText {
                    path: "/h/.ctxloom/config.yaml".to_string(),
                    text: text.to_string(),
                },
            );
            state.home = Some(0);
            if let Some(p) = state.project.as_mut() {
                *p += 1;
            }
        }
    }
}

/// A path as a bundle's file name below the tree: slash separated, no escape.
fn clean(path: &str) -> Result<(), Failure> {
    if !ctxloom_ports::is_plain_relative(path) {
        return fail(&format!("bad path {path}"));
    }
    Ok(())
}

impl ContentRepo for Mem {
    fn secret_overlay_looseness(&self, bundle: &str, server: &str) -> Option<(String, String)> {
        let key = format!("{bundle}/{server}");
        self.lock()
            .loose
            .contains(&key)
            .then(|| (format!("/h/secrets/{key}.yaml"), "644".to_string()))
    }

    fn secret_overlay(&self, bundle: &str, server: &str) -> Result<Option<String>, Failure> {
        let key = format!("{bundle}/{server}");
        if self.lock().unreadable.contains(&key) {
            return fail("the overlay cannot be read");
        }
        Ok(self.lock().overlays.get(&key).cloned())
    }

    fn has_root(&self) -> Result<bool, Failure> {
        Ok(self.lock().root)
    }

    fn bundle_names(&self) -> Result<Vec<String>, Failure> {
        Ok(self.lock().trees.keys().cloned().collect())
    }

    fn read_tree(&self, name: &str) -> Result<TreeFiles, Failure> {
        Ok(self
            .lock()
            .trees
            .get(name)
            .map(|t| {
                t.iter()
                    .map(|(p, f)| (p.clone(), f.bytes.clone()))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn manifest_path(&self, name: &str) -> String {
        format!("/p/.ctxloom/content/bundles/v2/{name}/bundle.yaml")
    }

    fn apply(&self, name: &str, changes: &[Change]) -> Result<(), Failure> {
        let mut state = self.lock();
        if let Some(why) = state.refuse_apply.take() {
            return fail(&why);
        }
        for change in changes {
            match change {
                Change::Write(Put { path, .. })
                | Change::Remove { path }
                | Change::RemoveDir { path } => clean(path)?,
            }
        }
        state.log.push(format!("apply {name}"));
        let tree = state.trees.entry(name.to_string()).or_default();
        for change in changes {
            match change {
                Change::Write(put) => {
                    tree.insert(
                        put.path.clone(),
                        File {
                            bytes: put.bytes.clone(),
                            exec: put.executable,
                        },
                    );
                }
                Change::Remove { path } => {
                    tree.remove(path);
                }
                Change::RemoveDir { path } => {
                    let prefix = format!("{path}/");
                    tree.retain(|p, _| !p.starts_with(&prefix));
                }
            }
        }
        Ok(())
    }

    fn bundle_dir_in(&self, app_dir: &str, name: &str) -> String {
        format!("{app_dir}/content/bundles/v2/{name}")
    }

    /// The bundle's files become the user's at its new place.
    fn move_into(&self, name: &str, app_dir: &str) -> Result<bool, Failure> {
        let at = self.bundle_dir_in(app_dir, name);
        let mut state = self.lock();
        let below = format!("{at}/");
        if state.user.keys().any(|p| p.starts_with(&below)) {
            return Ok(false);
        }
        state.log.push(format!("move_into {name} {app_dir}"));
        let tree = state.trees.remove(name).unwrap_or_default();
        for (path, file) in tree {
            state.user.insert(format!("{at}/{path}"), file);
        }
        Ok(true)
    }

    fn claim(&self, name: &str) -> Result<bool, Failure> {
        let mut state = self.lock();
        if state.trees.contains_key(name) || state.claimed.contains(name) {
            return Ok(false);
        }
        state.log.push(format!("claim {name}"));
        state.claimed.insert(name.to_string());
        state.trees.entry(name.to_string()).or_default();
        Ok(true)
    }

    fn remove_bundle(&self, name: &str) -> Result<(), Failure> {
        let mut state = self.lock();
        state.log.push(format!("remove_bundle {name}"));
        state.trees.remove(name);
        state.claimed.remove(name);
        Ok(())
    }

    fn bundle_dir(&self, name: &str) -> String {
        format!("/p/.ctxloom/content/bundles/v2/{name}")
    }
}

impl ConfigFiles for Mem {
    fn source(&self) -> Source {
        if self.lock().home_only {
            Source::Home
        } else {
            Source::Project
        }
    }

    fn app_dir(&self) -> String {
        "/p/.ctxloom".to_string()
    }

    fn layers(&self) -> Result<Vec<LayerText>, Failure> {
        Ok(self.lock().layers.clone())
    }

    fn project_dotenv(&self, read: bool) -> ctxloom_ports::ProjectDotenvText {
        match (&self.lock().dotenv, read) {
            (Some(text), true) => ctxloom_ports::ProjectDotenvText::Text(text.clone()),
            (Some(_), false) => ctxloom_ports::ProjectDotenvText::Withheld,
            (None, _) => ctxloom_ports::ProjectDotenvText::Absent,
        }
    }

    fn secret_file(&self, path: &str) -> Result<Option<String>, Failure> {
        let mut state = self.lock();
        state.secrets_asked.push(path.to_string());
        Ok(state.secrets.get(path).cloned())
    }

    fn project_layer_path(&self) -> Option<String> {
        let state = self.lock();
        let project = state.project?;
        (state.home != Some(project)).then(|| state.layers[project].path.clone())
    }

    fn layer(&self, scope: Scope) -> Result<Option<LayerText>, Failure> {
        let state = self.lock();
        let at = match scope {
            Scope::Project => state.project,
            Scope::Home => state.home,
        };
        Ok(at.map(|i| state.layers[i].clone()))
    }

    fn layer_path(&self, scope: Scope) -> String {
        match scope {
            Scope::Project => "/p/.ctxloom/config.yaml".to_string(),
            Scope::Home => "/h/.ctxloom/config.yaml".to_string(),
        }
    }

    fn write_layer(&self, scope: Scope, text: &str) -> Result<(), Failure> {
        let mut state = self.lock();
        state.log.push(format!("write_layer {scope:?}"));
        set_layer(&mut state, scope, text);
        Ok(())
    }
}

impl UserFiles for Mem {
    fn exists(&self, path: &str) -> Result<bool, Failure> {
        let path = &slashed(path);
        let state = self.lock();
        let dir = format!("{path}/");
        Ok(state.user.contains_key(path) || state.user.keys().any(|p| p.starts_with(&dir)))
    }

    fn is_dir(&self, path: &str) -> Result<bool, Failure> {
        let path = &slashed(path);
        let dir = format!("{path}/");
        Ok(self.lock().user.keys().any(|p| p.starts_with(&dir)))
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>, Failure> {
        let path = &slashed(path);
        match self.lock().user.get(path) {
            Some(f) => Ok(f.bytes.clone()),
            None => fail(&format!("no file {path}")),
        }
    }

    fn read_tree(&self, dir: &str) -> Result<TreeFiles, Failure> {
        let dir = &slashed(dir);
        let state = self.lock();
        let prefix = format!("{dir}/");
        let found: TreeFiles = state
            .user
            .iter()
            .filter_map(|(p, f)| {
                p.strip_prefix(&prefix)
                    .map(|rest| (rest.to_string(), f.bytes.clone()))
            })
            .collect();
        if found.is_empty() {
            return fail(&format!("no directory {dir}"));
        }
        Ok(found)
    }

    fn write_file(&self, path: &str, bytes: &[u8], overwrite: bool) -> Result<bool, Failure> {
        let path = &slashed(path);
        let mut state = self.lock();
        if !overwrite && state.user.contains_key(path) {
            return Ok(false);
        }
        state.log.push(format!("write_file {path}"));
        state.user.insert(
            path.to_string(),
            File {
                bytes: bytes.to_vec(),
                exec: false,
            },
        );
        Ok(true)
    }

    fn write_tree(&self, dir: &str, files: &[Put]) -> Result<(), Failure> {
        let dir = &slashed(dir);
        let mut state = self.lock();
        state.log.push(format!("write_tree {dir}"));
        for put in files {
            state.user.insert(
                format!("{dir}/{}", put.path),
                File {
                    bytes: put.bytes.clone(),
                    exec: put.executable,
                },
            );
        }
        Ok(())
    }
}

impl Scaffold for Mem {
    fn app_dir(&self) -> String {
        "/work/.ctxloom".to_string()
    }

    fn exists(&self, rel: &str) -> Result<bool, Failure> {
        let state = self.lock();
        let dir = format!("{rel}/");
        Ok(state.scaffold.contains_key(rel) || state.scaffold.keys().any(|p| p.starts_with(&dir)))
    }

    fn read(&self, rel: &str) -> Result<Option<Vec<u8>>, Failure> {
        Ok(self.lock().scaffold.get(rel).map(|file| file.bytes.clone()))
    }

    fn is_new(&self) -> Result<bool, Failure> {
        Ok(self.lock().fresh)
    }

    fn write(&self, files: &[Put]) -> Result<(), Failure> {
        let mut state = self.lock();
        state.fresh = false;
        state.log.push("scaffold".to_string());
        for put in files {
            state.scaffold.insert(
                put.path.clone(),
                File {
                    bytes: put.bytes.clone(),
                    exec: put.executable,
                },
            );
        }
        Ok(())
    }
}

impl Editor for Mem {
    fn edit(
        &self,
        _command: &EditorCommand,
        file_name: &str,
        content: &str,
    ) -> Result<String, Failure> {
        let mut state = self.lock();
        state
            .edits
            .push((file_name.to_string(), content.to_string()));
        match state.editor.as_mut() {
            Some(editor) => editor(file_name, content).or_else(|why| fail(&why)),
            None => Ok(content.to_string()),
        }
    }

    fn open(&self, _command: &EditorCommand, path: &str) -> Result<(), Failure> {
        self.lock().opened.push(path.to_string());
        Ok(())
    }
}

impl Mem {
    /// The programs asked for their loadout, in the order they were asked.
    pub fn asked_companions(&self) -> Vec<String> {
        self.lock().asked.iter().map(|(p, _)| p.clone()).collect()
    }

    /// The sites the programs were asked at, in order (D1).
    pub fn probe_sites(&self) -> Vec<ProbeSite> {
        self.lock().asked.iter().map(|(_, s)| s.clone()).collect()
    }
}

impl CompanionProbe for Mem {
    fn find(&self, program: &str, _site: &ProbeSite) -> Option<String> {
        match self.lock().companions.get(program) {
            Some(CompanionLoadout::Absent) => None,
            _ => Some(format!("/bin/{program}")),
        }
    }

    fn loadout(&self, program: &str, site: &ProbeSite) -> CompanionLoadout {
        let mut state = self.lock();
        state.asked.push((program.to_string(), site.clone()));
        state
            .companions
            .get(program)
            .cloned()
            .unwrap_or_else(|| CompanionLoadout::NoLoadout("exit status: 1".to_string()))
    }
}

/// What a test sets up.
#[derive(Default)]
pub struct Setup<'a> {
    pub bundles: &'a [(&'a str, &'a [(&'a str, &'a str)])],
    pub layers: &'a [&'a str],
    pub home_only: bool,
    /// The project has no bundles directory.
    pub no_root: bool,
    /// Bundle files whose mode on disk is executable: what no read takes
    /// (a skill's sidecar says, owner ruling 2026-11-12), so a test can show
    /// it is not read.
    pub executable: &'a [&'a str],
    pub environ: &'a [(&'a str, &'a str)],
    /// The loadout each registered companion's program answers with, by the
    /// companion's name; one not listed is there and has no loadout (and is
    /// not said).
    pub companions: &'a [(&'a str, CompanionLoadout)],
    /// ctxloom's built-in bundles join the project's catalog, as the
    /// composition root has them (rulings 110, 111).
    pub builtins: bool,
    /// The text of the project's `.env`; none, it has none.
    pub dotenv: Option<&'a str>,
    /// The secret files there are, by path as a template writes it.
    pub secret_files: &'a [(&'a str, &'a str)],
    /// The tree's MCP secrets overlay (D-secrets), by `<bundle>/<server>`: the
    /// text of `secrets/<bundle>/<server>.yaml`.
    pub overlays: &'a [(&'a str, &'a str)],
    /// The overlays, as `<bundle>/<server>`, whose file others can read.
    pub loose_overlays: &'a [&'a str],
    /// The overlays, as `<bundle>/<server>`, whose read fails.
    pub unreadable_overlays: &'a [&'a str],
}

impl Setup<'_> {
    /// The library, and the world it works in.
    pub fn fixture(&self) -> (Library, Arc<Mem>) {
        let mut state = State {
            root: !self.no_root,
            home_only: self.home_only,
            trees: BTreeMap::new(),
            claimed: BTreeSet::new(),
            layers: Vec::new(),
            project: None,
            home: None,
            user: BTreeMap::new(),
            scaffold: BTreeMap::new(),
            fresh: false,
            log: Vec::new(),
            editor: None,
            companions: self
                .companions
                .iter()
                .map(|(n, l)| (library::companion::program(n), l.clone()))
                .collect(),
            asked: Vec::new(),
            edits: Vec::new(),
            opened: Vec::new(),
            refuse_apply: None,
            dotenv: self.dotenv.map(ToString::to_string),
            secrets: self
                .secret_files
                .iter()
                .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
                .collect(),
            secrets_asked: Vec::new(),
            overlays: self
                .overlays
                .iter()
                .map(|(server, text)| ((*server).to_string(), (*text).to_string()))
                .collect(),
            loose: self
                .loose_overlays
                .iter()
                .map(ToString::to_string)
                .collect(),
            unreadable: self
                .unreadable_overlays
                .iter()
                .map(ToString::to_string)
                .collect(),
        };
        for (name, files) in self.bundles {
            let mut tree = tree_of(files);
            for (path, file) in &mut tree {
                file.exec = self.executable.contains(&path.as_str());
            }
            state.trees.insert((*name).to_string(), tree);
        }
        for (i, text) in self.layers.iter().enumerate() {
            state.layers.push(LayerText {
                path: format!("/p/.ctxloom/layer-{i}.yaml"),
                text: (*text).to_string(),
            });
        }
        let count = state.layers.len();
        if count > 0 {
            state.project = Some(count - 1);
        }
        if count > 1 {
            state.home = Some(0);
        }
        let mem = Arc::new(Mem {
            state: Mutex::new(state),
        });
        let library = Library::new(
            mem.clone(),
            mem.clone(),
            self.environ
                .iter()
                .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
                .collect(),
            declared(),
        )
        .with_write_ports(WritePorts {
            user: mem.clone(),
            scaffold: mem.clone(),
            editor: mem.clone(),
        })
        .with_companions(mem.clone());
        let library = if self.builtins {
            library.with_builtins()
        } else {
            library
        };
        (library, mem)
    }

    pub fn library(&self) -> Library {
        self.fixture().0
    }
}

/// The flags of an ordinary invocation.
pub fn plain() -> Flags {
    Flags::default()
}

/// A bundle envelope with a version, for a tree.
pub const ENVELOPE: (&str, &str) = ("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n");

pub const CONFIG: &str = "schema_version: 11\n";

/// What the engine adapters declare, for a test that has none to ask: the
/// shipped engines and the mocks the acceptance tests drive.
pub fn declared() -> library::config::declared::Declared {
    use library::config::declared::{Declared, DeclaredEngine};
    let real = |name: &str| match name {
        "claude-code" => DeclaredEngine::new(name, &["subscription", "api-key", "login", "none"]),
        "opencode" => DeclaredEngine::new(name, &["provider-keys", "login", "none"]),
        other => DeclaredEngine::new(other, &["none"]),
    };
    Declared {
        engines: [
            "claude-code",
            "mock",
            "mock-launch",
            "mock-lossy",
            "mock-noskills",
            "opencode",
        ]
        .into_iter()
        .map(real)
        .collect(),
    }
}
