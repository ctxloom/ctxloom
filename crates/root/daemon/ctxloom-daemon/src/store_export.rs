//! The hidden verb `ctxloom store export [<out.jsonl>]`: the store's rows as JSONL, written by
//! the angzarr this build is pinned to, for the build of a later generation to import
//! (`ctxloom-store-sqlite`'s export). It is no command of the command line's: it is not in the
//! help, and no daemon is started for it.
//!
//! The daemon is the store's one writer, so the verb does not ask it to serve the export: it
//! REFUSES while any process holds the store ([`ctxloom_store_sqlite::ExportError::Held`]),
//! and exports a copy otherwise, so nothing it does can reach the store. With no target it
//! writes `<home>/.ctxloom/ctxloom.db.export.jsonl` beside the store, the name the later build
//! looks for; a target that exists is refused.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ctxloom_store_sqlite::{ExportError, Exported, Stores};
use file_system::{Fs, Os};
use process_env::EnvSnapshot;

/// The first word of the verb: `ctxloom store export`.
pub const STORE_VERB: &str = "store";

/// The verb's one subcommand.
pub const EXPORT_WORD: &str = "export";

/// Export the user's store under `env`'s home to `target` (beside the store when none): see the
/// module.
pub fn export_store(env: &EnvSnapshot, target: Option<&Path>) -> Result<Exported, ExportError> {
    let host = os::host();
    let fs: Arc<dyn Fs> = match env.cwd().and_then(|cwd| Os::new(host.clone(), &cwd)) {
        Ok(fs) => Arc::new(fs),
        Err(why) => Arc::new(Os::without_cwd(host, why)),
    };
    let home: PathBuf = env
        .home()
        .map(|home| Path::new(home).join(".ctxloom"))
        .unwrap_or_else(|| PathBuf::from(".ctxloom"));
    let stores = Stores::new(fs, home);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| ExportError::Write {
            path: String::new(),
            detail: error.to_string(),
        })?;
    runtime.block_on(stores.export(target))
}
