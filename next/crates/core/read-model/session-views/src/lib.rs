//! What the daemon reads of the runs of the new core, which live in the runners' processes: the list of sessions, the transcript and the inbox.
//! Each is a projector, called by the runner's application over the runners' door under its own name, with a table of its own. Every row
//! has the sequence of its event, so that an event told again changes nothing, and a row is moved on only by a later one.

angzarr_embedded::include_generated!();

pub mod default_worker_list;
mod inbox;

pub use inbox::InboxRow;

use std::sync::Arc;

use angzarr_embedded::angzarr_router::cpb::{ProjectRequest, ProjectResponse, ProjectorService};
use angzarr_embedded::angzarr_router::error::{CodedError, RetryableStatus};
use angzarr_embedded::angzarr_router::page_event;
use angzarr_embedded::{BoxFuture, Deadline, Payload as _};
use angzarr_store_sqlite::sqlx::{self, Row as _, SqlitePool};
use run_v2::domain::RunEvent;

/// The names under which the runners' applications call the two projectors (the names of the page).
pub const LIST: &str = "worker-list";
pub const TRANSCRIPT: &str = "transcript";
/// The projector of the inbox: the asks of the runs, for the person to answer.
pub const INBOX: &str = "inbox";
/// Every projector that the runners' applications call by name over the runners' door.
pub const NAMES: [&str; 3] = [LIST, TRANSCRIPT, INBOX];

const TABLES: [&str; 9] = [
    "CREATE TABLE IF NOT EXISTS new_workers (name TEXT PRIMARY KEY, role TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL DEFAULT '', \
     orchestrator TEXT NOT NULL DEFAULT '', title TEXT NOT NULL DEFAULT '', state TEXT NOT NULL DEFAULT 'resting', \
     why TEXT NOT NULL DEFAULT '', session INTEGER NOT NULL DEFAULT 0, waits INTEGER NOT NULL DEFAULT 0, accepted INTEGER NOT NULL DEFAULT 0, directory TEXT NOT NULL DEFAULT '', seq INTEGER NOT NULL DEFAULT -1)",
    "CREATE TABLE IF NOT EXISTS new_sessions (session TEXT PRIMARY KEY, state TEXT NOT NULL, why TEXT NOT NULL DEFAULT '', \
     detail TEXT NOT NULL DEFAULT '', seq INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS new_runs (root BLOB PRIMARY KEY, run TEXT NOT NULL, session TEXT NOT NULL, state TEXT NOT NULL, \
     how TEXT NOT NULL DEFAULT '', seq INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS new_transcript (root BLOB NOT NULL, seq INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, \
     PRIMARY KEY (root, seq))",
    "CREATE TABLE IF NOT EXISTS new_inbox (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, root BLOB NOT NULL, \
     seq INTEGER NOT NULL, session TEXT NOT NULL, run TEXT NOT NULL, call TEXT NOT NULL, what TEXT NOT NULL, options TEXT NOT NULL, \
     until INTEGER NOT NULL, UNIQUE (root, seq))",
    "CREATE TABLE IF NOT EXISTS new_inbox_marks (name TEXT PRIMARY KEY, how TEXT NOT NULL, at INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS new_inbox_runs (root BLOB PRIMARY KEY, run TEXT NOT NULL, session TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS new_damaged (name TEXT PRIMARY KEY, seq INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS new_looks (run TEXT PRIMARY KEY, session TEXT NOT NULL, phase TEXT NOT NULL, seq INTEGER NOT NULL)",
];

/// One worker in the list: who there is, whose child, why it rests, which session is the present one, and how many messages wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worked {
    pub name: String,
    pub role: String,
    pub kind: String,
    pub orchestrator: String,
    pub title: String,
    /// `resting`, `set up` (it has had a start), `stopped`, `halted`, `damaged` or `closed`.
    pub state: String,
    /// For `halted`: why.
    pub why: String,
    /// Its record cannot be read, and has not been set aside since: later states (stopped, a close that failed) do not say otherwise.
    pub damaged: bool,
    pub session: u32,
    pub waits: u32,
    /// How many messages the worker has accepted in all, held or given on.
    pub accepted: u32,
    /// Where it works: its own worktree once made, else its orchestrator's directory or the one it was opened in.
    pub directory: String,
}

/// What an event of the worker changes of its row; the row is moved on by an event that is later than the last it has.
pub(crate) enum Patch<'a> {
    /// Its own worktree is made, and it works there.
    Directory(&'a str),
    Opened {
        role: &'a str,
        kind: &'a str,
        orchestrator: &'a str,
        title: &'a str,
        directory: &'a str,
    },
    /// A session of the worker is wanted, and what its state is by then: it starts (running), rests, or sleeps (stopped).
    Session(u32, &'static str),
    State(&'a str, &'a str),
    /// The run of the worker is made: the worker is set up, unless a close was asked meanwhile and is not over.
    SetUp,
    Waits(u32),
    Waiting,
    Accepted,
}

/// A name of a session (`worker.3`) or a run (`worker.3.2`; empty for a session that has no run) as what it is counted by: what comes
/// before its last number, and the number.
fn counted(name: &str) -> (String, u64) {
    name.rsplit_once('.')
        .map_or((name.to_owned(), 0), |(before, n)| {
            (before.to_owned(), n.parse().unwrap_or(0))
        })
}

/// One run in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub session: String,
    pub run: String,
    /// `starting`, `working`, `idle` or `ended`.
    pub state: String,
    /// How it ended, once it has; for a session that was refused, why.
    pub how: String,
    /// For a session that was refused: what it is about (the code of the judge, the names of servers).
    pub detail: String,
    /// For a session that was refused: what to do about it.
    pub advice: String,
}

/// What to do about a refused start, in the person's words: the reason is a word of the page, the detail is what it is about.
/// [inferred] The words.
pub fn advice_of(why: &str, detail: &str) -> String {
    match (why, detail) {
        ("RoleRefused", detail) if detail.split('\u{1f}').next() == Some("no-such-role") => {
            "the role is not in the library any more: choose a role that is (ctxloom role list)"
                .to_owned()
        }
        ("RoleRefused", _) => format!(
            "the role is refused ({detail}): see what it says with ctxloom role show, and mend it"
        ),
        ("NeedsTheHost", _) => {
            "the project needs your yes to run on the host: ctxloom project trust".to_owned()
        }
        ("Other", detail) if detail.starts_with("start-too-large") => {
            "the role brings more than a start can hold: take the large item out of the role, or make it smaller".to_owned()
        }
        ("StartNotMade", _) => "the start was not made in its time: resume it again, or ask again".to_owned(),
        ("ServersDiffer", _) => {
            format!("the servers of the role changed since they were judged ({detail}): ask again")
        }
        ("NewVersion", _) => {
            "a new version of ctxloom could not be used in time: ask again".to_owned()
        }
        _ => "ask again, or see the daemon's log".to_owned(),
    }
}

/// One thing said in a session, in the order in which it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// `given` (handed to the agent) or `answer` (what a turn ended with).
    pub kind: String,
    pub text: String,
}

/// The two read models, over the daemon's pool.
#[derive(Clone, Debug)]
pub struct Views {
    pool: SqlitePool,
    /// Bumped whenever a row changes: whoever follows a session looks again, and nobody polls.
    changes: Arc<tokio::sync::watch::Sender<u64>>,
}

impl Views {
    pub async fn create(pool: SqlitePool) -> Result<Views, sqlx::Error> {
        for table in TABLES {
            sqlx::query(table).execute(&pool).await?;
        }
        Ok(Views {
            pool,
            changes: Arc::new(tokio::sync::watch::channel(0).0),
        })
    }

    /// Returns once the list holds what `holds` asks of it: now, or when a row changes.
    pub async fn until(
        &self,
        mut holds: impl FnMut(&[Listed]) -> bool,
    ) -> Result<Vec<Listed>, sqlx::Error> {
        let mut changed = self.changes.subscribe();
        loop {
            // The subscription is made before the look, so a change between the two is not missed.
            let rows = self.list().await?;
            if holds(&rows) {
                return Ok(rows);
            }
            if changed.changed().await.is_err() {
                return Ok(rows);
            }
        }
    }

    fn changed(&self) {
        self.changes.send_modify(|n| *n += 1);
    }

    /// A receiver that is told when a row changes: made before a look, so that a change after the look is not missed.
    pub fn watch(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The handler of the projector `name`, or none if there is no such projector.
    pub fn handler(&self, name: &str) -> Option<Arc<dyn ProjectorService>> {
        match name {
            LIST => Some(Arc::new(ListHandler(self.clone()))),
            TRANSCRIPT => Some(Arc::new(TranscriptHandler(self.clone()))),
            INBOX => Some(Arc::new(InboxHandler(self.clone()))),
            _ => None,
        }
    }

    /// Every worker, by its name.
    pub async fn workers(&self) -> Result<Vec<Worked>, sqlx::Error> {
        let rows = sqlx::query("SELECT name, role, kind, orchestrator, title, state, why, session, waits, accepted, directory, \
             EXISTS (SELECT 1 FROM new_damaged d WHERE d.name = new_workers.name) AS damaged FROM new_workers ORDER BY name")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .map(|r| Worked {
                name: r.get("name"),
                role: r.get("role"),
                kind: r.get("kind"),
                orchestrator: r.get("orchestrator"),
                title: r.get("title"),
                state: r.get("state"),
                why: r.get("why"),
                damaged: r.get("damaged"),
                session: u32::try_from(r.get::<i64, _>("session")).unwrap_or(0),
                waits: u32::try_from(r.get::<i64, _>("waits")).unwrap_or(0),
                accepted: u32::try_from(r.get::<i64, _>("accepted")).unwrap_or(0),
                directory: r.get("directory"),
            })
            .collect())
    }

    /// Returns once the workers hold what `holds` asks of them: now, or when a row changes.
    pub async fn until_workers(
        &self,
        mut holds: impl FnMut(&[Worked]) -> bool,
    ) -> Result<Vec<Worked>, sqlx::Error> {
        let mut changed = self.changes.subscribe();
        loop {
            let rows = self.workers().await?;
            if holds(&rows) {
                return Ok(rows);
            }
            if changed.changed().await.is_err() {
                return Ok(rows);
            }
        }
    }

    /// Whether the worker's record is damaged goes by the sequence of the event that says so: a later event than the last folded.
    /// The worker's state and its damaged flag in one transaction: a read never sees the one without the other.
    pub(crate) async fn worker_damaged_is(
        &self,
        name: &str,
        seq: i64,
        state: (&str, &str),
        damaged: bool,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        worker_on(&mut tx, name, seq, Patch::State(state.0, state.1)).await?;
        damaged_on(&mut tx, name, seq, damaged).await?;
        tx.commit().await?;
        self.changed();
        Ok(())
    }

    pub(crate) async fn worker_is(
        &self,
        name: &str,
        seq: i64,
        patch: Patch<'_>,
    ) -> Result<(), sqlx::Error> {
        let mut conn = self.pool.acquire().await?;
        worker_on(&mut conn, name, seq, patch).await?;
        self.changed();
        Ok(())
    }

    /// The runs that the daemon looks at: those that the session has as running, ending or settling, with the phase. A run that is over, or
    /// whose session is, is not here. The daemon's look at the runners' locks is made from this list, and from no other.
    pub async fn looks(&self) -> Result<Vec<(String, String, String)>, sqlx::Error> {
        let rows = sqlx::query("SELECT run, session, phase FROM new_looks ORDER BY run")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .map(|r| (r.get("run"), r.get("session"), r.get("phase")))
            .collect())
    }

    /// Returns once the runs that are looked at hold what `holds` asks of them: now, or when a run is looked at or is not any more.
    pub async fn until_looks(
        &self,
        mut holds: impl FnMut(&[(String, String, String)]) -> bool,
    ) -> Result<Vec<(String, String, String)>, sqlx::Error> {
        let mut changed = self.changes.subscribe();
        loop {
            let looks = self.looks().await?;
            if holds(&looks) {
                return Ok(looks);
            }
            if changed.changed().await.is_err() {
                return Ok(looks);
            }
        }
    }

    pub(crate) async fn look_is(
        &self,
        run: &str,
        phase: &str,
        seq: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR IGNORE INTO new_looks (run, session, phase, seq) VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(run)
        .bind(worker_rules::session_of(run))
        .bind(phase)
        .bind(seq)
        .execute(&self.pool)
        .await?;
        sqlx::query("UPDATE new_looks SET phase = ?2, seq = ?3 WHERE run = ?1 AND seq < ?3")
            .bind(run)
            .bind(phase)
            .bind(seq)
            .execute(&self.pool)
            .await?;
        self.changed();
        Ok(())
    }

    pub(crate) async fn look_over(&self, run: &str, _seq: i64) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM new_looks WHERE run = ?1")
            .bind(run)
            .execute(&self.pool)
            .await?;
        self.changed();
        Ok(())
    }

    pub(crate) async fn looks_over_session(&self, session: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM new_looks WHERE session = ?1")
            .bind(session)
            .execute(&self.pool)
            .await?;
        self.changed();
        Ok(())
    }

    /// Every run, by its name; a session that has no run (it was refused, or its runner never came) is one row with no run, and what the
    /// session says of it.
    pub async fn list(&self) -> Result<Vec<Listed>, sqlx::Error> {
        // A session that has ended is ended, whatever the last event of its run that came over the door said: the key of a run that ended is
        // taken back with its end, and what its runner had still to tell is refused from then on. Whether a run lives is the session's
        // word as well: a session at rest has no run that lives, though the run could not record its own end (its store was damaged).
        let rows = sqlx::query(
            "SELECT r.session AS session, r.run AS run, \
             CASE WHEN s.state IN ('ended', 'refused') THEN s.state WHEN s.state = 'resting' THEN 'ended' ELSE r.state END AS state, r.how AS how, \
             COALESCE(s.detail, '') AS detail \
             FROM new_runs r LEFT JOIN new_sessions s ON s.session = r.session \
             UNION ALL SELECT s.session, '', s.state, s.why, s.detail FROM new_sessions s \
             WHERE NOT EXISTS (SELECT 1 FROM new_runs r WHERE r.session = s.session) ORDER BY 2, 1",
        )
        .fetch_all(&self.pool)
        .await?;
        let mut listed: Vec<Listed> = rows
            .iter()
            .map(|r| {
                let (how, detail): (String, String) = (r.get("how"), r.get(4));
                let state: String = r.get("state");
                Listed {
                    session: r.get("session"),
                    run: r.get("run"),
                    advice: if state == "refused" {
                        advice_of(&how, &detail)
                    } else {
                        String::new()
                    },
                    state,
                    how,
                    detail,
                }
            })
            .collect();
        // By the numbers of the session and of the run: as text, run 10 would stand before run 2, and the latest run would be a wrong one.
        listed.sort_by_cached_key(|l| (counted(&l.session), counted(&l.run)));
        Ok(listed)
    }

    /// What was said in the session, run by run and in the order of the events.
    pub async fn transcript(&self, session: &str) -> Result<Vec<Said>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT t.kind AS kind, t.text AS text FROM new_transcript t JOIN new_runs r ON r.root = t.root \
             WHERE r.session = ?1 ORDER BY r.run, t.seq",
        )
        .bind(session)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| Said {
                kind: r.get("kind"),
                text: r.get("text"),
            })
            .collect())
    }

    async fn move_on(
        &self,
        root: &[u8],
        seq: i64,
        state: &str,
        how: &str,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            "UPDATE new_runs SET state = ?1, how = ?2, seq = ?3 WHERE root = ?4 AND seq < ?3",
        )
        .bind(state)
        .bind(how)
        .bind(seq)
        .bind(root)
        .execute(&self.pool)
        .await?;
        // Whoever follows the list looks again: a run that moves on is a row that changes.
        self.changed();
        Ok(())
    }

    /// What the session says of itself: `opened`, `refused` (with why) and `ended`, by the sequence of the event.
    pub(crate) async fn session_is(
        &self,
        session: &str,
        seq: i64,
        (state, why, detail): (&str, &str, &str),
    ) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT OR IGNORE INTO new_sessions (session, state, why, detail, seq) VALUES (?1, ?2, ?3, ?5, ?4)")
            .bind(session)
            .bind(state)
            .bind(why)
            .bind(seq)
            .bind(detail)
            .execute(&self.pool)
            .await?;
        sqlx::query("UPDATE new_sessions SET state = ?2, why = CASE WHEN ?3 = '' THEN why ELSE ?3 END, detail = CASE WHEN ?5 = '' THEN detail ELSE ?5 END, seq = ?4 WHERE session = ?1 AND seq < ?4")
            .bind(session)
            .bind(state)
            .bind(why)
            .bind(seq)
            .bind(detail)
            .execute(&self.pool)
            .await?;
        self.changed();
        Ok(())
    }

    async fn say(&self, root: &[u8], seq: i64, kind: &str, text: &str) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR REPLACE INTO new_transcript (root, seq, kind, text) VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(root)
        .bind(seq)
        .bind(kind)
        .bind(text)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn listed(&self, root: &[u8], seq: i64, event: &RunEvent) -> Result<(), sqlx::Error> {
        match event {
            RunEvent::RunBegun(begun) => {
                let run = &begun.launch.run;
                // A run that goes on after a typed clear has its agent already.
                let state = if begun.took_over == run_v2::domain::TookOver::default() {
                    "starting"
                } else {
                    "idle"
                };
                sqlx::query(
                    "INSERT OR IGNORE INTO new_runs (root, run, session, state, seq) VALUES (?1, ?2, ?3, ?5, ?4)",
                )
                .bind(root)
                .bind(run)
                .bind(worker_rules::session_of(run))
                .bind(seq)
                .bind(state)
                .execute(&self.pool)
                .await?;
                self.changed();
            }
            RunEvent::AgentStarted(_) | RunEvent::TurnEnded(_) => {
                self.move_on(root, seq, "idle", "").await?;
            }
            RunEvent::TurnStarted(_) => self.move_on(root, seq, "working", "").await?,
            RunEvent::RunEnded(ended) => {
                self.move_on(root, seq, "ended", &format!("{:?}", ended.how))
                    .await?;
            }
            _ => {}
        }
        Ok(())
    }

    async fn transcribed(
        &self,
        root: &[u8],
        seq: i64,
        event: &RunEvent,
    ) -> Result<(), sqlx::Error> {
        match event {
            RunEvent::MessageHandedOver(handed) => {
                self.say(root, seq, "given", &handed.item.text).await?;
            }
            RunEvent::TurnEnded(ended) if !ended.text.is_empty() => {
                self.say(root, seq, "answer", &ended.text).await?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Which {
    List,
    Transcript,
    Inbox,
}

struct ListHandler(Views);
struct TranscriptHandler(Views);
struct InboxHandler(Views);

fn failed(why: &sqlx::Error) -> CodedError {
    let _ = why;
    // The store is there again soon, or the daemon is ending: the event is told again.
    CodedError::retryable_bug(RetryableStatus::Unavailable, "session-views-store", [])
}

async fn project(
    views: &Views,
    which: Which,
    request: &ProjectRequest,
) -> Result<ProjectResponse, CodedError> {
    let book = request.events.clone().unwrap_or_default();
    let root = book
        .cover
        .and_then(|c| c.root)
        .map(|r| r.value.to_vec())
        .unwrap_or_default();
    for page in &book.pages {
        let Some(any) = page_event(page) else {
            continue;
        };
        let Ok(event) = RunEvent::from_any(any) else {
            continue;
        };
        let seq = i64::try_from(page.plain_sequence()).unwrap_or(i64::MAX);
        match which {
            Which::List => views.listed(&root, seq, &event).await,
            Which::Transcript => views.transcribed(&root, seq, &event).await,
            Which::Inbox => {
                let at = page
                    .meta
                    .as_ref()
                    .and_then(|m| m.recorded_at.as_ref())
                    .map_or(0, |t| t.seconds);
                views.inboxed(&root, seq, at, &event).await
            }
        }
        .map_err(|e| failed(&e))?;
    }
    Ok(ProjectResponse::default())
}

macro_rules! handler {
    ($name:ident, $which:expr) => {
        impl ProjectorService for $name {
            fn project<'a>(
                &'a self,
                request: &'a ProjectRequest,
                _: Deadline,
            ) -> BoxFuture<'a, Result<ProjectResponse, CodedError>> {
                Box::pin(project(&self.0, $which, request))
            }
        }
    };
}

handler!(ListHandler, Which::List);
handler!(TranscriptHandler, Which::Transcript);
handler!(InboxHandler, Which::Inbox);

async fn damaged_on(
    conn: &mut sqlx::SqliteConnection,
    name: &str,
    seq: i64,
    damaged: bool,
) -> Result<(), sqlx::Error> {
    if damaged {
            sqlx::query("INSERT INTO new_damaged (name, seq) VALUES (?1, ?2) ON CONFLICT (name) DO UPDATE SET seq = ?2 WHERE seq < ?2")
        } else {
            sqlx::query("DELETE FROM new_damaged WHERE name = ?1 AND seq < ?2")
        }
        .bind(name)
        .bind(seq)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn worker_on(
    conn: &mut sqlx::SqliteConnection,
    name: &str,
    seq: i64,
    patch: Patch<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO new_workers (name) VALUES (?1)")
        .bind(name)
        .execute(&mut *conn)
        .await?;
    let (sql, a, b, c, d): (&str, String, String, String, String) = match patch {
            Patch::Opened { role, kind, orchestrator, title, .. } => (
                "UPDATE new_workers SET role = ?3, kind = ?4, orchestrator = ?5, title = ?6, directory = ?7, seq = ?2 WHERE name = ?1 AND seq < ?2",
                role.to_owned(), kind.to_owned(), orchestrator.to_owned(), title.to_owned(),
            ),
            Patch::Directory(_) => (
                "UPDATE new_workers SET directory = ?7, seq = ?2 WHERE name = ?1 AND seq < ?2",
                String::new(), String::new(), String::new(), String::new(),
            ),
            Patch::Session(n, state) => (
                "UPDATE new_workers SET session = CAST(?3 AS INTEGER), state = ?4, seq = ?2 WHERE name = ?1 AND seq < ?2",
                n.to_string(), (*state).to_owned(), String::new(), String::new(),
            ),
            Patch::State(state, why) => (
                "UPDATE new_workers SET state = ?3, why = ?4, seq = ?2 WHERE name = ?1 AND seq < ?2",
                state.to_owned(), why.to_owned(), String::new(), String::new(),
            ),
            Patch::SetUp => (
                "UPDATE new_workers SET state = CASE WHEN state = 'closing' THEN state ELSE 'set up' END, why = CASE WHEN state = 'closing' THEN why ELSE '' END, seq = ?2 WHERE name = ?1 AND seq < ?2",
                String::new(), String::new(), String::new(), String::new(),
            ),
            Patch::Waits(n) => (
                "UPDATE new_workers SET waits = CAST(?3 AS INTEGER), seq = ?2 WHERE name = ?1 AND seq < ?2",
                n.to_string(), String::new(), String::new(), String::new(),
            ),
            Patch::Accepted => (
                "UPDATE new_workers SET accepted = accepted + 1, seq = ?2 WHERE name = ?1 AND seq < ?2",
                String::new(), String::new(), String::new(), String::new(),
            ),
            Patch::Waiting => (
                "UPDATE new_workers SET waits = waits + 1, accepted = accepted + 1, seq = ?2 WHERE name = ?1 AND seq < ?2",
                String::new(), String::new(), String::new(), String::new(),
            ),
        };
    let directory = match &patch {
        Patch::Opened { directory, .. } | Patch::Directory(directory) => (*directory).to_owned(),
        _ => String::new(),
    };
    sqlx::query(sql)
        .bind(name)
        .bind(seq)
        .bind(a)
        .bind(b)
        .bind(c)
        .bind(d)
        .bind(directory)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
