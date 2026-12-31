//! What the daemon records of a library's changes: the commands that change the files tell it what they did, and a look at the
//! library tells it what somebody else did. One stream for each library, named by its folder. The daemon keeps ids and paths; the
//! files are beside the command, and a text never comes here.

use std::sync::Arc;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded_host::App;
use angzarr_store_sqlite::SqliteStore;
use library_changes::domain::{
    Changed, File, LibraryChangesClient, LibraryChangesEvent, LibraryChangesRoot,
};
use worker_ports::{LibraryChange, LibraryChangeRecorded, LibraryFile, LibraryObserved};

type Shop = App<Arc<SqliteStore>>;

/// How long a call to the application may take before it is given up: the same as angzarr's own limit of a handler.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// The namespace of the roots of the libraries' streams.
const LIBRARIES: uuid::Uuid = uuid::Uuid::from_bytes([
    0x63, 0x74, 0x78, 0x6c, 0x6f, 0x6f, 0x6d, 0x2d, 0x6c, 0x69, 0x62, 0x72, 0x61, 0x72, 0x79, 0x2d,
]);

/// The root of a library's stream: the same folder, the same root.
fn root(library: &str) -> LibraryChangesRoot {
    let id = uuid::Uuid::new_v5(&LIBRARIES, library.as_bytes());
    LibraryChangesRoot::of(Uuid::from_bytes(*id.as_bytes()))
}

/// Looks at the library: told for the first time, it is what later looks are compared with; after that, whatever differs from what the
/// record holds is recorded as somebody else's change. `call` is the look: the same call, the same look.
pub async fn observe(
    shop: Arc<Shop>,
    call: &str,
    library: &str,
    files: Vec<LibraryFile>,
) -> Result<LibraryObserved, String> {
    let files: Vec<File> = files
        .into_iter()
        .map(|f| File {
            path: f.path,
            id: f.id,
        })
        .collect();
    let client = LibraryChangesClient::new(shop);
    client
        .baseline_library(root(library))
        .files(files.clone())
        .send(&format!("{call}/baseline"), LIMIT)
        .await
        .map_err(|e| e.to_string())?;
    let answer = client
        .observe_library(root(library))
        .files(files)
        .send(&format!("{call}/observe"), LIMIT)
        .await
        .map_err(|e| e.to_string())?;
    let found = answer
        .events()
        .map_err(|e| e.to_string())?
        .iter()
        .map(|event| match event {
            LibraryChangesEvent::ChangeRecorded(recorded) => recorded.files.len(),
            LibraryChangesEvent::LibraryBaselined(_) => 0,
        })
        .sum::<usize>();
    Ok(LibraryObserved {
        found: u32::try_from(found).unwrap_or(u32::MAX),
    })
}

/// A change that a command made, told with the ids it measured. Told again under the same `change` it is one record: the command id
/// is the change's, and the aggregate holds the names it has recorded.
pub async fn record(
    shop: Arc<Shop>,
    library: &str,
    change: &str,
    files: Vec<LibraryChange>,
) -> Result<LibraryChangeRecorded, String> {
    let files: Vec<Changed> = files
        .into_iter()
        .map(|f| Changed {
            file: f.file,
            before: f.before,
            after: f.after,
        })
        .collect();
    let answer = LibraryChangesClient::new(shop)
        .record_change(root(library))
        .change(change.to_string())
        .files(files)
        .send(&format!("{library}:{change}/record"), LIMIT)
        .await
        .map_err(|e| e.to_string())?;
    let recorded = !answer.events().map_err(|e| e.to_string())?.is_empty();
    Ok(LibraryChangeRecorded { recorded })
}
