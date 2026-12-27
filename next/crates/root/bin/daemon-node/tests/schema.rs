mod common;
use angzarr_store_sqlite::sqlx::{self, Row as _};
use common::*;
#[tokio::test(flavor = "multi_thread")]
async fn schema() {
    let world = World::new("schema");
    let node = world.start().await;
    let (_p, _) = open_terminal(&node, "o", "planner").await;
    let pool = node.daemon().pool.clone();
    for r in sqlx::query("SELECT name, sql FROM sqlite_master WHERE type='table'")
        .fetch_all(&pool)
        .await
        .unwrap()
    {
        let n: String = r.get(0);
        let s: Option<String> = r.get(1);
        if n.contains("event") {
            eprintln!("TABLE {n}: {s:?}");
        }
    }
    node.shutdown().await;
}
