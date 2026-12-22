//! The user's own engine settings, recorded as the stream of their own
//! (owner ruling 2026-11-25; the audit stamp alone, accepted default
//! 2026-12-17): a launch scans the files where the caller stands, sends each
//! as a fact carrying its path, presence and content id (the aggregate records
//! only a change), and names the sequence of the stream it saw, so the record
//! says which settings a launch had. The bytes are never recorded.

use angzarr_embedded::v1::Cover;
use run_ports::{Edge, SettingsFile, SettingsFileKind};
use runs_application::AppError as CoreError;

use crate::error::RunError;

fn kind_of(kind: SettingsFileKind) -> user_settings::SettingsKind {
    match kind {
        SettingsFileKind::Claude => user_settings::SettingsKind::ClaudeSettings,
        SettingsFileKind::OpencodeConfig => user_settings::SettingsKind::OpencodeConfig,
        SettingsFileKind::OpencodeModel => user_settings::SettingsKind::OpencodeModel,
    }
}

/// The fact that records `file`: its place and content id, none when it is not there.
fn fact_of(file: &SettingsFile) -> user_settings::RecordSettingsObserved {
    user_settings::RecordSettingsObserved {
        kind: kind_of(file.kind),
        path: file.path.clone(),
        present: file.bytes.is_some(),
        content_id: file
            .bytes
            .as_deref()
            .map(library_tree::content_id)
            .unwrap_or_default(),
    }
}

/// Record what `files` say on the user-settings stream through `edge`, a file
/// that is not there as absent (the aggregate records only a change, so one
/// never seen records nothing), and answer the sequence of its last event: none when there is no file and the
/// stream is empty.
pub(crate) async fn observed<E: Edge>(
    edge: &E,
    files: &[SettingsFile],
) -> Result<Option<u64>, RunError> {
    let cover = Cover {
        aggregate: user_settings::SETTINGS_DOMAIN.to_string(),
        root: Some(user_settings::settings_root()),
        edition: None,
    };
    // The key names the stream's head the scan read, so content the stream
    // once held and left (A, B, A) is a new fact on its return, while a
    // re-scan of a file that has not changed since is a DUPLICATE.
    let head = edge.head(&cover).await.map_err(|e| {
        RunError::Session(CoreError::Failed {
            reason: e.to_string(),
        })
    })?;
    for file in files {
        let fact = fact_of(file);
        let key = format!("settings:{}:{}:{head}", fact.kind as i32, fact.content_id);
        edge.record(sessions::fact_book(cover.clone(), &fact, &key))
            .await
            .map_err(|e| {
                RunError::Session(CoreError::Failed {
                    reason: e.to_string(),
                })
            })?;
    }
    let pages = edge.events(&cover, 0).await.map_err(|e| {
        RunError::Session(CoreError::Failed {
            reason: e.to_string(),
        })
    })?;
    Ok(pages
        .last()
        .map(|page| page.sequence.as_ref().map_or(0, |at| at.sequence)))
}

#[cfg(test)]
#[path = "settings_log.test.rs"]
mod tests;
