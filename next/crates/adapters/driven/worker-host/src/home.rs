use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use engine_ports::{
    Engine, HomeFile, LaunchSurfaces, LeftOut, PrepareRequest, Prepared, SessionHome,
};
use file_system::{Fs, Kind, Perms};
use os::Mode;
use worker_ports::{StartOrder, WorkerAt};

use crate::{HostError, Places};

/// What became of the program's login in the worker's home. Its content is never read, written, logged or tested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// The home's login file is now a link to the person's own.
    Linked,
    /// There was something at the home's login file already, and it is left as it is.
    AlreadyThere,
    /// The person has no login file where the program keeps it.
    NoSource,
    /// Not shared by design: a worker without a terminal is given no file (its credentials come by variable), the
    /// program has no login file, or the system cannot link it.
    NotShared,
}

/// What a home was made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub home: PathBuf,
    /// Where the program was given its guidance.
    pub context_path: PathBuf,
    pub login: Login,
    /// The person's own settings that the adapter left out, by path (never their content).
    pub left_out: Vec<LeftOut>,
}

/// Makes the worker's own configuration folder for its agent program: the files that the program's adapter says a
/// home holds (settings with ctxloom's hooks, the MCP entry of ctxloom's tools, the role's own permission
/// settings as the role gave them, the guidance) and, for a worker with a terminal, a link to the person's login.
///
/// The adapter (`engine-claude`) decides what the files are, so the join is at the composition root, which gives
/// this the adapter as an [`Engine`]: an adapter may not depend on another. Nothing here knows Claude.
pub struct WorkerHomes {
    places: Places,
    fs: Arc<dyn Fs>,
}

impl WorkerHomes {
    pub fn new(places: Places, fs: Arc<dyn Fs>) -> WorkerHomes {
        WorkerHomes { places, fs }
    }

    /// Makes (again) the home of `order`'s worker, for the person whose home is `user_home`. Files that the
    /// adapter writes each time are written whole each time; what the program keeps of its own (its state, its
    /// sessions) is merged or left, as the adapter says.
    pub fn make(
        &self,
        engine: &dyn Engine,
        order: &StartOrder,
        user_home: &Path,
    ) -> Result<Made, HostError> {
        self.make_with(engine, order, user_home, LaunchSurfaces::default())
    }

    /// [`WorkerHomes::make`], and with what the role brings besides its guidance (`surfaces`: commands, skills, servers and hooks, as the
    /// caller made them from the library's files). The adapter writes them into the home: a server's entry can hold a secret, so the home's
    /// files are as private as any other of its files, and nothing here prints or keeps them.
    pub fn make_with(
        &self,
        engine: &dyn Engine,
        order: &StartOrder,
        user_home: &Path,
        surfaces: LaunchSurfaces,
    ) -> Result<Made, HostError> {
        let home = self.places.worker_home(&order.worker)?;
        self.places.make_dir(&*self.fs, &home)?;
        let interactive = order.at == WorkerAt::Terminal;
        let request = PrepareRequest {
            home: home.display().to_string(),
            context: order.guidance.clone(),
            // Nothing of the person's own configuration crosses into a worker's home.
            offered: Vec::new(),
            interactive,
            cwd: Some(order.directory.display().to_string()),
            existing: self.existing(engine, &home)?,
            permissions: order.role.settings.clone(),
            session_home: SessionHome::Session,
            surfaces,
        };
        let prepared = engine
            .prepare(&request)
            .map_err(|e| HostError::Prepare { why: e.to_string() })?;
        self.write(&home, &prepared)?;
        let login = match interactive {
            true => self.link_login(engine, &home, user_home)?,
            false => Login::NotShared,
        };
        Ok(Made {
            context_path: PathBuf::from(&prepared.context_path),
            home,
            login,
            left_out: prepared.left_out,
        })
    }

    /// What the home holds now of the files the adapter merges into.
    fn existing(
        &self,
        engine: &dyn Engine,
        home: &Path,
    ) -> Result<std::collections::BTreeMap<String, Vec<u8>>, HostError> {
        let mut held = std::collections::BTreeMap::new();
        for rel in engine.merges() {
            let path = home.join(rel);
            match self.fs.read(&path) {
                Ok(bytes) => {
                    held.insert((*rel).to_owned(), bytes);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(HostError::files(&path, &e)),
            }
        }
        Ok(held)
    }

    fn write(&self, home: &Path, prepared: &Prepared) -> Result<(), HostError> {
        for file in &prepared.files {
            let path = self.home_path(home, file)?;
            self.put(&path, file)?;
        }
        for seed in &prepared.seeds {
            let path = self.home_path(home, seed)?;
            if self.fs.symlink_metadata(&path).is_err() {
                self.put(&path, seed)?;
            }
        }
        Ok(())
    }

    /// A home file is as private as a file with a key: the person's own settings that it may be made from can hold one.
    fn put(&self, path: &Path, file: &HomeFile) -> Result<(), HostError> {
        if let Some(dir) = path.parent() {
            self.places.make_dir(&*self.fs, dir)?;
        }
        let mode = match file.executable {
            true => Mode::from_bits(0o700),
            false => Mode::PRIVATE_FILE,
        };
        self.fs
            .write_atomic(path, &file.bytes, Perms::Exact(mode))
            .map_err(|e| HostError::files(path, &e))
    }

    /// Where `file` lies in the home: never outside it, whatever the adapter wrote.
    fn home_path(&self, home: &Path, file: &HomeFile) -> Result<PathBuf, HostError> {
        let rel = Path::new(&file.rel);
        match rel.components().all(|c| matches!(c, Component::Normal(_))) {
            true => Ok(home.join(rel)),
            false => Err(HostError::Outside {
                path: file.rel.clone(),
            }),
        }
    }

    /// The home's login file as a link to the person's, when there is one to link to. Only asked about by its
    /// metadata, never opened.
    fn link_login(
        &self,
        engine: &dyn Engine,
        home: &Path,
        user_home: &Path,
    ) -> Result<Login, HostError> {
        let creds = engine.credentials();
        let Some(file) = creds.login_file else {
            return Ok(Login::NotShared);
        };
        if creds.no_link_on.contains(&std::env::consts::OS) {
            return Ok(Login::NotShared);
        }
        let source = user_home.join(creds.user_dir).join(file);
        match self.fs.metadata(&source) {
            Ok(meta) if meta.kind == Kind::File => {}
            _ => return Ok(Login::NoSource),
        }
        let link = home.join(creds.home_dir).join(file);
        if self.fs.symlink_metadata(&link).is_ok() {
            return Ok(Login::AlreadyThere);
        }
        if let Some(dir) = link.parent() {
            self.places.make_dir(&*self.fs, dir)?;
        }
        self.fs
            .symlink_dir(&source, &link)
            .map_err(|e| HostError::files(&link, &e))?;
        Ok(Login::Linked)
    }
}

#[cfg(test)]
#[path = "home.test.rs"]
mod tests;
