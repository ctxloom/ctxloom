//! The sizes of the daemon's round futures, compiled only in tests as a
//! child of `daemon` so it can name the round's private steps.

use super::*;

/// The size in bytes of the unpolled future of the daemon's round and of its
/// two largest steps, by name: what every caller that awaits them holds.
pub(crate) fn round_futures<E: Edge + 'static, S: ReadStore + Store + Processed + Changes>(
    daemon: &mut Daemon<E>,
    store: &S,
    catalog: &Catalog,
) -> Vec<(&'static str, usize)> {
    let at = RunAt {
        session: String::new(),
        incarnation: 1,
    };
    let child = Child {
        harp: "",
        engine: "",
        project_dir: "",
        resume: None,
        session_id: None,
    };
    // One at a time: each future borrows the daemon mutably.
    let tick = std::mem::size_of_val(&daemon.tick(store, catalog, false));
    let plan = std::mem::size_of_val(&daemon.take_the_plan(false));
    let start = std::mem::size_of_val(&daemon.start("", at, &child));
    vec![("tick", tick), ("take_the_plan", plan), ("start", start)]
}
