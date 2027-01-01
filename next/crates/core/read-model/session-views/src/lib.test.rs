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
        .worker_damaged_is("w", 2, ("damaged", "why"), true)
        .await
        .expect("damaged");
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
        .worker_damaged_is("w", 6, ("resting", ""), false)
        .await
        .expect("aside");
    assert!(!views.workers().await.expect("workers")[0].damaged);
}

/// The state and the damaged flag of a worker are written together: when the write of the flag fails, a read does not find the state
/// "damaged" without the flag (or "resting" with it), which is what a read between two separate writes would find.
#[tokio::test]
async fn the_state_and_the_damaged_flag_of_a_worker_are_written_in_one_transaction() {
    let views = views().await;
    views
        .worker_is("w", 1, Patch::State("resting", ""))
        .await
        .expect("a worker");
    sqlx::query(
        "CREATE TRIGGER refuse_flag BEFORE INSERT ON new_damaged BEGIN SELECT RAISE(ABORT, 'refused'); END",
    )
    .execute(&views.pool)
    .await
    .expect("a trigger");
    views
        .worker_damaged_is("w", 2, ("damaged", "why"), true)
        .await
        .expect_err("the flag is refused");
    let w = &views.workers().await.expect("workers")[0];
    assert_eq!(
        (w.state.as_str(), w.damaged),
        ("resting", false),
        "the state was seen without the flag"
    );
}

/// A close that is asked before the session's start is told as set up (the two come from two streams, in either order) is still told as
/// closing: the later event does not hide it.
#[tokio::test]
async fn a_worker_that_is_closing_stays_closing_when_the_set_up_of_its_run_is_told_after_the_close()
{
    let views = views().await;
    views
        .worker_is("w", 2, Patch::State("resting", ""))
        .await
        .expect("resumed");
    views
        .worker_is("w", 3, Patch::State("closing", ""))
        .await
        .expect("closing");
    views.worker_is("w", 5, Patch::SetUp).await.expect("set up");
    assert_eq!(views.workers().await.expect("workers")[0].state, "closing");
}

/// The list is in the order of the numbers of the session and of the run, not of their text: the latest run of a session is the last,
/// run 10 after run 9, and session 10 after session 9.
#[tokio::test]
async fn runs_are_listed_by_the_numbers_of_the_session_and_the_run() {
    let views = views().await;
    for run in ["w.1.10", "w.1.2", "w.1.9", "w.10.1", "w.9.1", "w.2.1"] {
        let session = run.rsplit_once('.').expect("a run").0;
        run_row(&views, run, session, "ended").await;
    }
    let listed: Vec<String> = views
        .list()
        .await
        .expect("list")
        .into_iter()
        .map(|l| l.run)
        .collect();
    assert_eq!(
        listed,
        ["w.1.2", "w.1.9", "w.1.10", "w.2.1", "w.9.1", "w.10.1"]
    );
}

/// Angzarr hands a projector the events of up to eight streams at once, and the three views share one file with the store: writers of
/// many streams at once each land their row, none is refused as busy, and a row is its own stream's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_writes_of_many_streams_at_once_each_land_in_the_file_they_share() {
    let dir = test_dir::TestDir::new("views-at-once");
    let pool = angzarr_store_sqlite::sqlx::SqlitePool::connect_with(
        angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions::new()
            .filename(dir.path().join("daemon.db"))
            .create_if_missing(true),
    )
    .await
    .expect("a file pool");
    let views = Views::create(pool).await.expect("views");
    let writes = (0..32).map(|n| {
        let views = views.clone();
        async move {
            let name = format!("w{n}");
            for seq in 1..=8 {
                views
                    .worker_is(&name, seq, Patch::State("resting", ""))
                    .await?;
                views
                    .worker_damaged_is(&name, seq + 8, ("resting", ""), seq % 2 == 0)
                    .await?;
            }
            Ok::<_, sqlx::Error>(())
        }
    });
    for done in futures::future::join_all(writes).await {
        done.expect("a write refused");
    }
    let workers = views.workers().await.expect("workers");
    assert_eq!(workers.len(), 32);
    assert!(workers.iter().all(|w| w.state == "resting" && w.damaged));
}
