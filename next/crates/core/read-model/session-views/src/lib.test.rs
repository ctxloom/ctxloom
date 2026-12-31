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

/// A worker whose record cannot be read stays damaged through a stop and through a close that fails, until the record is set aside:
/// what the worker's state says last does not hide it.
#[tokio::test]
async fn a_worker_is_damaged_through_later_states_until_its_record_is_set_aside() {
    let views = views().await;
    views
        .worker_is("w", 1, Patch::State("resting", ""))
        .await
        .expect("a worker");
    assert!(!views.workers().await.expect("workers")[0].damaged);
    views
        .worker_is("w", 2, Patch::State("damaged", "why"))
        .await
        .expect("damaged");
    views.damaged_is("w", 2, true).await.expect("damaged");
    views
        .worker_is("w", 3, Patch::State("stopped", ""))
        .await
        .expect("stopped");
    views
        .worker_is("w", 4, Patch::State("closing", ""))
        .await
        .expect("closing");
    views
        .worker_is("w", 5, Patch::State("resting", ""))
        .await
        .expect("a failed close");
    let w = &views.workers().await.expect("workers")[0];
    assert_eq!(w.state, "resting");
    assert!(w.damaged, "a later state hid the damage");
    views
        .worker_is("w", 6, Patch::State("resting", ""))
        .await
        .expect("aside");
    views.damaged_is("w", 6, false).await.expect("aside");
    assert!(!views.workers().await.expect("workers")[0].damaged);
}
