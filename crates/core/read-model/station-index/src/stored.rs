//! The station index's rows: one document per station stream, written with the fold that changed
//! it, so a start restores the index instead of refolding every station stream. A change of what
//! is stored bumps [`SCHEMA`]: the projection is cleared and refolded.

use angzarr_embedded::Timestamp;
use projection_ports::{Collection, Doc, Op, ProjectionError, Shape};
use serde::{Deserialize, Serialize};
use station::{Station, StationKind};

use crate::{Folded, StationIndex};

/// The station index's schema generation.
pub(crate) const SCHEMA: u32 = 1;

const STATIONS: Collection = Collection {
    name: "stations",
    index: &[],
};

pub(crate) const SHAPE: Shape = Shape {
    schema: SCHEMA,
    state_types: &[],
    collections: &[STATIONS],
};

#[derive(Serialize, Deserialize)]
struct Stored {
    site: String,
    attached: bool,
    bootstrap_digest: String,
    bootstrap_spent: bool,
    attach_digest: String,
    retired: bool,
    kind: Option<i32>,
    parent: String,
    attached_at: Option<(i64, i32)>,
}

fn corrupt(why: impl std::fmt::Display) -> ProjectionError {
    ProjectionError::Corrupt {
        projection: "station-index".to_string(),
        ext_err_txt: why.to_string(),
    }
}

/// The operations that make the projection say what `index` holds of the streams a fold touched.
pub(crate) fn changes(index: &StationIndex) -> Vec<Op> {
    index
        .dirty
        .iter()
        .map(|root| {
            let key = hex::encode(root);
            match index.rows.get(root) {
                None => Op::Delete {
                    collection: "stations",
                    key,
                },
                Some(folded) => Op::Put(Doc {
                    collection: "stations",
                    key,
                    index: Vec::new(),
                    body: serde_json::to_vec(&Stored {
                        site: folded.state.site.clone(),
                        attached: folded.state.attached,
                        bootstrap_digest: hex::encode(&folded.state.bootstrap_digest),
                        bootstrap_spent: folded.state.bootstrap_spent,
                        attach_digest: hex::encode(&folded.state.attach_digest),
                        retired: folded.state.retired,
                        kind: folded.kind.map(i32::from),
                        parent: folded.parent.clone(),
                        attached_at: folded.attached_at.map(|at| (at.seconds, at.nanos)),
                    })
                    .unwrap_or_default(),
                }),
            }
        })
        .collect()
}

/// Rebuild `index` from the documents the projection holds.
pub(crate) fn restore(index: &mut StationIndex, docs: Vec<Doc>) -> Result<(), ProjectionError> {
    for doc in docs {
        let root = hex::decode(&doc.key).map_err(corrupt)?;
        let stored: Stored = serde_json::from_slice(&doc.body).map_err(corrupt)?;
        if !stored.site.is_empty() {
            index.roots.insert(stored.site.clone(), root.clone());
        }
        index.rows.insert(
            root,
            Folded {
                state: Station {
                    site: stored.site,
                    attached: stored.attached,
                    bootstrap_digest: hex::decode(&stored.bootstrap_digest).map_err(corrupt)?,
                    bootstrap_spent: stored.bootstrap_spent,
                    attach_digest: hex::decode(&stored.attach_digest).map_err(corrupt)?,
                    retired: stored.retired,
                },
                kind: stored
                    .kind
                    .map(|kind| StationKind::try_from(kind).map_err(corrupt))
                    .transpose()?,
                parent: stored.parent,
                attached_at: stored
                    .attached_at
                    .map(|(seconds, nanos)| Timestamp { seconds, nanos }),
            },
        );
    }
    Ok(())
}
