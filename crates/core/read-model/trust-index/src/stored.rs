//! The trust index's rows: one document per trust stream, written with the fold that changed it,
//! so a start restores the index instead of refolding every trust stream. A change of what is
//! stored bumps [`SCHEMA`]: the projection is cleared and refolded.

use angzarr_embedded::Timestamp;
use projection_ports::{Collection, Doc, Op, ProjectionError, Shape};
use serde::{Deserialize, Serialize};

use crate::{TrustIndex, TrustRow};

/// The trust index's schema generation.
pub(crate) const SCHEMA: u32 = 1;

const TRUSTS: Collection = Collection {
    name: "trusts",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[TRUSTS],
};

#[derive(Serialize, Deserialize)]
struct Stored {
    name: String,
    project_id: String,
    trusted: bool,
    user: String,
    grant_time: Option<(i64, i32)>,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "trust-index".to_string(),
        ext_err_txt: why.to_string(),
    }
}

/// The operations that make the projection say what `index` holds of the streams a fold touched.
pub(crate) fn changes(index: &TrustIndex) -> Vec<Op> {
    index
        .dirty
        .iter()
        .map(|root| {
            let key = hex::encode(root);
            match index.rows.get(root) {
                None => Op::Delete {
                    collection: "trusts",
                    key,
                },
                Some(row) => Op::Put(Doc {
                    collection: "trusts",
                    key,
                    index: Vec::new(),
                    body: serde_json::to_vec(&Stored {
                        name: row.name.clone(),
                        project_id: row.project_id.clone(),
                        trusted: row.trusted,
                        user: row.user.clone(),
                        grant_time: row.grant_time.map(|at| (at.seconds, at.nanos)),
                    })
                    .unwrap_or_default(),
                }),
            }
        })
        .collect()
}

/// Rebuild `index` from the documents the projection holds.
pub(crate) fn restore(index: &mut TrustIndex, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in docs {
        let root = hex::decode(&doc.key).map_err(corrupt)?;
        let stored: Stored = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        index.rows.insert(
            root,
            TrustRow {
                name: stored.name,
                project_id: stored.project_id,
                trusted: stored.trusted,
                user: stored.user,
                grant_time: stored
                    .grant_time
                    .map(|(seconds, nanos)| Timestamp { seconds, nanos }),
            },
        );
    }
    Ok(())
}
