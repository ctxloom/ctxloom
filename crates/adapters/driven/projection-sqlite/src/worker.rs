//! The writer thread: it owns the file's one connection and answers each job.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;

use projection_ports::{
    Adopted, Cell, ColumnKind, Commit, Doc, ProjectionError, Query, Shape, Snapshot, StreamMark,
};
use sea_query::SqliteQueryBuilder;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteSynchronous};
use sqlx::{Connection, Executor, Row, SqliteConnection};

use crate::{schema, statements, unavailable};

/// A statement's text as sqlx 0.9 takes runtime text: asserted safe. Every statement of this file is
/// built by sea-query (identifiers quoted, every value bound apart from the text) from the shape's
/// declared names, or is one of the file's own table names that sqlite_master reports, quoted when dropped.
fn safe(sql: String) -> sqlx::AssertSqlSafe<String> {
    sqlx::AssertSqlSafe(sql)
}

pub(crate) type Reply<T> = Sender<Result<T, ProjectionError>>;

/// One call to the writer.
pub(crate) enum Job {
    Load(Reply<Snapshot>),
    Marks(Reply<Vec<StreamMark>>),
    Commit(Commit, Reply<()>),
    Query(Query, Reply<Vec<Doc>>),
    Adopt(Vec<u8>, Reply<Adopted>),
    Clear(Reply<()>),
    Stop,
}

/// Why the file did not open.
pub(crate) enum Opened {
    /// SQLite says it is not a database, or is damaged: set it aside.
    Unreadable(String),
    /// Anything else: said, the file untouched.
    Failed(String),
}

impl Opened {
    pub(crate) fn into_error(self, name: &str, after: &str) -> ProjectionError {
        let why = match self {
            Opened::Unreadable(why) | Opened::Failed(why) => why,
        };
        let why = if after.is_empty() {
            why
        } else {
            format!("{why} (after setting aside an unreadable file: {after})")
        };
        unavailable(name, why)
    }
}

/// SQLite's primary result codes for a file that is not, or no longer, a database.
const NOT_A_DATABASE: i32 = 26;
const CORRUPT: i32 = 11;

fn failure(error: sqlx::Error) -> Opened {
    let unreadable = error
        .as_database_error()
        .and_then(|database| database.code())
        .and_then(|code| code.parse::<i32>().ok())
        .is_some_and(|code| matches!(code & 0xff, NOT_A_DATABASE | CORRUPT));
    if unreadable {
        Opened::Unreadable(error.to_string())
    } else {
        Opened::Failed(error.to_string())
    }
}

/// Start the writer: it opens `file`, tells `opened` whether it cleared it, and answers `jobs`.
pub(crate) fn spawn(
    name: String,
    file: PathBuf,
    shape: Shape,
    opened: Sender<Result<bool, Opened>>,
    jobs: Receiver<Job>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(e) => {
                let _ = opened.send(Err(Opened::Failed(e.to_string())));
                return;
            }
        };
        runtime.block_on(async move {
            let mut conn = match connect(&file).await {
                Ok(conn) => conn,
                Err(e) => {
                    let _ = opened.send(Err(failure(e)));
                    return;
                }
            };
            match prepare(&mut conn, &shape).await {
                Ok(cleared) => {
                    let _ = opened.send(Ok(cleared));
                }
                Err(e) => {
                    let _ = conn.close().await;
                    let _ = opened.send(Err(failure(e)));
                    return;
                }
            }
            while let Ok(job) = jobs.recv() {
                match job {
                    Job::Load(reply) => {
                        let _ = reply.send(load(&mut conn, &name, &shape).await);
                    }
                    Job::Marks(reply) => {
                        let _ = reply.send(marks_of(&mut conn, &name).await);
                    }
                    Job::Commit(commit, reply) => {
                        let _ = reply.send(commit_to(&mut conn, &name, &shape, commit).await);
                    }
                    Job::Query(query, reply) => {
                        let _ = reply.send(query_of(&mut conn, &name, &shape, &query).await);
                    }
                    Job::Adopt(store, reply) => {
                        let _ = reply.send(adopt_to(&mut conn, &name, &shape, &store).await);
                    }
                    Job::Clear(reply) => {
                        let _ = reply.send(clear_all(&mut conn, &name, &shape).await);
                    }
                    Job::Stop => break,
                }
            }
            let _ = conn.close().await;
        });
    })
}

async fn connect(file: &std::path::Path) -> Result<SqliteConnection, sqlx::Error> {
    let options = SqliteConnectOptions::new()
        .filename(file)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(std::time::Duration::from_secs(5));
    SqliteConnection::connect_with(&options).await
}

/// Make the file's tables, or clear them when it was made for another shape:
/// whether it cleared one.
async fn prepare(conn: &mut SqliteConnection, shape: &Shape) -> Result<bool, sqlx::Error> {
    let fingerprint = shape.fingerprint();
    conn.execute(safe(schema::meta().build(SqliteQueryBuilder)))
        .await?;
    let (sql, values) = statements::stamp_read();
    let stamped: Option<String> = sqlx::query_with(safe(sql), values)
        .fetch_optional(&mut *conn)
        .await?
        .map(|row| row.get(0));
    if stamped.as_deref() == Some(fingerprint.as_str()) {
        return Ok(false);
    }
    let mut tx = conn.begin().await?;
    let (sql, values) = statements::tables();
    let names: Vec<String> = sqlx::query_with(safe(sql), values)
        .fetch_all(&mut *tx)
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect();
    for table in names {
        tx.execute(safe(statements::drop_table(&table))).await?;
    }
    tx.execute(safe(schema::meta().build(SqliteQueryBuilder)))
        .await?;
    tx.execute(safe(schema::marks().build(SqliteQueryBuilder)))
        .await?;
    for statement in schema::collections(shape) {
        tx.execute(safe(statement)).await?;
    }
    let (sql, values) = statements::stamp_write(&fingerprint);
    sqlx::query_with(safe(sql), values)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // A file with no stamp was new, or one a build before stamping made: only a stamp
    // that differed says a shape changed under stored rows.
    Ok(stamped.is_some())
}

fn storage(name: &str, error: sqlx::Error) -> ProjectionError {
    unavailable(name, error)
}

async fn commit_to(
    conn: &mut SqliteConnection,
    name: &str,
    shape: &Shape,
    commit: Commit,
) -> Result<(), ProjectionError> {
    let mut built = Vec::with_capacity(commit.ops.len() + 1);
    for op in &commit.ops {
        built.push(statements::op(name, shape, op)?);
    }
    if let Some(mark) = &commit.mark {
        built.push(statements::mark(mark));
    }
    let mut tx = conn.begin().await.map_err(|e| storage(name, e))?;
    for (sql, values) in built {
        sqlx::query_with(safe(sql), values)
            .execute(&mut *tx)
            .await
            .map_err(|e| storage(name, e))?;
    }
    tx.commit().await.map_err(|e| storage(name, e))
}

fn doc_of(
    name: &str,
    collection: &projection_ports::Collection,
    row: &sqlx::sqlite::SqliteRow,
) -> Result<Doc, ProjectionError> {
    let corrupt = |e: sqlx::Error| ProjectionError::Corrupt {
        projection: name.to_string(),
        ext_err_txt: e.to_string(),
    };
    let mut index = Vec::with_capacity(collection.index.len());
    for (at, def) in collection.index.iter().enumerate() {
        index.push(match def.kind {
            ColumnKind::Text => Cell::Text(row.try_get(at + 2).map_err(corrupt)?),
            ColumnKind::Integer => Cell::Integer(row.try_get(at + 2).map_err(corrupt)?),
        });
    }
    Ok(Doc {
        collection: collection.name,
        key: row.try_get(0).map_err(corrupt)?,
        body: row.try_get(1).map_err(corrupt)?,
        index,
    })
}

async fn query_of(
    conn: &mut SqliteConnection,
    name: &str,
    shape: &Shape,
    query: &Query,
) -> Result<Vec<Doc>, ProjectionError> {
    let collection = statements::declared(name, shape, query.collection)?;
    let (sql, values) = statements::select(name, shape, query)?;
    let rows = sqlx::query_with(safe(sql), values)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| storage(name, e))?;
    rows.iter()
        .map(|row| doc_of(name, collection, row))
        .collect()
}

async fn load(
    conn: &mut SqliteConnection,
    name: &str,
    shape: &Shape,
) -> Result<Snapshot, ProjectionError> {
    let mut docs = Vec::new();
    for collection in shape.collections {
        docs.extend(query_of(conn, name, shape, &Query::all(collection.name)).await?);
    }
    let marks = marks_of(conn, name).await?;
    Ok(Snapshot { docs, marks })
}

async fn marks_of(
    conn: &mut SqliteConnection,
    name: &str,
) -> Result<Vec<StreamMark>, ProjectionError> {
    let (sql, values) = statements::marks();
    let rows = sqlx::query_with(safe(sql), values)
        .fetch_all(&mut *conn)
        .await
        .map_err(|e| storage(name, e))?;
    let corrupt = |e: sqlx::Error| ProjectionError::Corrupt {
        projection: name.to_string(),
        ext_err_txt: e.to_string(),
    };
    let mut marks = Vec::with_capacity(rows.len());
    for row in &rows {
        let edition: String = row.try_get(2).map_err(corrupt)?;
        let next: i64 = row.try_get(3).map_err(corrupt)?;
        let secs: Option<i64> = row.try_get(4).map_err(corrupt)?;
        let nanos: Option<i32> = row.try_get(5).map_err(corrupt)?;
        marks.push(StreamMark {
            domain: row.try_get(0).map_err(corrupt)?,
            root: row.try_get(1).map_err(corrupt)?,
            edition: (!edition.is_empty()).then_some(edition),
            next: u64::try_from(next).map_err(|_| ProjectionError::Corrupt {
                projection: name.to_string(),
                ext_err_txt: "a negative mark".to_string(),
            })?,
            at: secs.zip(nanos),
        });
    }
    Ok(marks)
}

/// The store's identity as the file keeps it: lowercase hex.
fn hex(identity: &[u8]) -> String {
    identity.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Every document and mark of the file deleted, in one transaction.
async fn clear_all(
    conn: &mut SqliteConnection,
    name: &str,
    shape: &Shape,
) -> Result<(), ProjectionError> {
    let mut tx = conn.begin().await.map_err(|e| storage(name, e))?;
    for table in shape
        .collections
        .iter()
        .map(|collection| schema::table_of(collection.name))
        .chain(std::iter::once(schema::MARKS.to_string()))
    {
        let (sql, values) = statements::delete_all(&table);
        sqlx::query_with(safe(sql), values)
            .execute(&mut *tx)
            .await
            .map_err(|e| storage(name, e))?;
    }
    tx.commit().await.map_err(|e| storage(name, e))
}

/// Stamp the file with the store's identity, clearing it first when it holds rows of another
/// store or of none known: the replaced-store guard.
async fn adopt_to(
    conn: &mut SqliteConnection,
    name: &str,
    shape: &Shape,
    store: &[u8],
) -> Result<Adopted, ProjectionError> {
    let wanted = hex(store);
    let (sql, values) = statements::identity_read();
    let stamped: Option<String> = sqlx::query_with(safe(sql), values)
        .fetch_optional(&mut *conn)
        .await
        .map_err(|e| storage(name, e))?
        .map(|row| row.get(0));
    if stamped.as_deref() == Some(wanted.as_str()) {
        return Ok(Adopted::Kept);
    }
    let held = !marks_of(conn, name).await?.is_empty();
    if held {
        clear_all(conn, name, shape).await?;
    }
    let (sql, values) = statements::identity_write(&wanted);
    sqlx::query_with(safe(sql), values)
        .execute(&mut *conn)
        .await
        .map_err(|e| storage(name, e))?;
    Ok(if held {
        Adopted::Cleared
    } else {
        Adopted::Kept
    })
}
