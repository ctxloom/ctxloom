use angzarr_store_sqlite::sqlx::sqlite::SqlitePoolOptions;

use super::*;

async fn views() -> Views {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("a pool");
    Views::create(pool).await.expect("views")
}

async fn run_row(views: &Views, run: &str, session: &str, state: &str) {
    sqlx::query("INSERT INTO new_runs (root, run, session, state, seq) VALUES (?1, ?2, ?3, ?4, 1)")
        .bind(run.as_bytes())
        .bind(run)
        .bind(session)
        .bind(state)
        .execute(&views.pool)
        .await
        .expect("a row");
}

/// Whether a run lives is the session's word. A run that was idle when its runner was lost, whose store could not be opened to say that
/// it ended, is over once the session says so: the session rests, and the row is not "idle" for ever.
#[tokio::test]
async fn a_run_that_the_session_has_over_is_ended_whatever_the_run_said_last() {
    let views = views().await;
    run_row(&views, "w.1.1", "w.1", "idle").await;
    views
        .session_is("w.1", 2, ("starting", "", ""))
        .await
        .expect("a session");
    assert_eq!(views.list().await.expect("list")[0].state, "idle");
    views
        .session_is("w.1", 3, ("resting", "", ""))
        .await
        .expect("a session");
    assert_eq!(views.list().await.expect("list")[0].state, "ended");
}
