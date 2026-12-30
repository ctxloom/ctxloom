//! The inbox of the new core: what the asks of its runs need of the person. A projector that follows `run` and is no domain: each ask that
//! a run raises is an entry, named from the event, and ends once, as the run says. An event told again changes nothing.

use angzarr_store_sqlite::sqlx::{self, Row as _};
use harp_core::{name_for, HashSize, NameOptions};
use run_v2::domain::{AskEnded, AskHow, AskRaised, RunBegun, RunEvent};

use crate::Views;

/// One entry of the inbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InboxRow {
    pub name: String,
    pub session: String,
    pub run: String,
    /// The call that raised the ask, which the run knows it by.
    pub call: String,
    /// What the ask would do, in a line: `Bash: rm -rf build/`.
    pub what: String,
    /// The options that the agent's program offers, in its words.
    pub options: Vec<String>,
    /// Until when the ask can be answered, in seconds of the epoch.
    pub until: i64,
    /// How it ended (`answered`, `declined`, `closed`) and when, in seconds of the epoch; none while it is open.
    pub ended: Option<(String, i64)>,
}

/// What an ask would do, in a line a person can read: `Bash: rm -rf build/`. A program that sent no command is shown its input whole.
fn ask_text(tool: &str, input: &str) -> String {
    let shown = serde_json::from_str::<serde_json::Value>(input)
        .ok()
        .and_then(|v| v.get("command").and_then(|c| c.as_str()).map(str::to_owned))
        .unwrap_or_else(|| input.to_owned());
    format!("{tool}: {shown}")
}

fn how_word(how: AskHow) -> &'static str {
    match how {
        AskHow::Answered => "answered",
        AskHow::Declined => "declined",
        AskHow::Closed => "closed",
    }
}

impl Views {
    /// The entries, oldest first; those that have ended too when `ended` says so.
    pub async fn inbox(&self, ended: bool) -> Result<Vec<InboxRow>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT e.name, e.session, e.run, e.call, e.what, e.options, e.until, m.how, m.at \
             FROM new_inbox e LEFT JOIN new_inbox_marks m ON m.name = e.name ORDER BY e.id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|r| {
                let options: String = r.get("options");
                let how: Option<String> = r.get("how");
                InboxRow {
                    name: r.get("name"),
                    session: r.get("session"),
                    run: r.get("run"),
                    call: r.get("call"),
                    what: r.get("what"),
                    options: options.lines().map(str::to_owned).collect(),
                    until: r.get("until"),
                    ended: how.map(|how| (how, r.get::<i64, _>("at"))),
                }
            })
            .filter(|row| ended || row.ended.is_none())
            .collect())
    }

    /// The entry of that name, open or ended.
    pub async fn inbox_entry(&self, name: &str) -> Result<Option<InboxRow>, sqlx::Error> {
        Ok(self
            .inbox(true)
            .await?
            .into_iter()
            .find(|row| row.name == name))
    }

    pub(crate) async fn inboxed(
        &self,
        root: &[u8],
        seq: i64,
        at: i64,
        event: &RunEvent,
    ) -> Result<(), sqlx::Error> {
        match event {
            RunEvent::RunBegun(begun) => self.inbox_run(root, begun).await,
            RunEvent::AskRaised(raised) => self.inbox_raised(root, seq, raised).await,
            RunEvent::AskEnded(ended) => self.inbox_ended(root, at, ended).await,
            _ => Ok(()),
        }
    }

    /// The run that a stream is of: the names of the entries and what the answer needs are the run's, which the stream does not say.
    async fn inbox_run(&self, root: &[u8], begun: &RunBegun) -> Result<(), sqlx::Error> {
        sqlx::query("INSERT OR IGNORE INTO new_inbox_runs (root, run, session) VALUES (?1, ?2, ?3)")
            .bind(root)
            .bind(&begun.launch.run)
            .bind(worker_rules::session_of(&begun.launch.run))
            .execute(&self.pool)
            .await
            .map(drop)
    }

    async fn inbox_raised(
        &self,
        root: &[u8],
        seq: i64,
        raised: &AskRaised,
    ) -> Result<(), sqlx::Error> {
        let known = sqlx::query("SELECT 1 FROM new_inbox WHERE root = ?1 AND seq = ?2")
            .bind(root)
            .bind(seq)
            .fetch_optional(&self.pool)
            .await?
            .is_some();
        if known {
            return Ok(());
        }
        let (run, session): (String, String) =
            sqlx::query("SELECT run, session FROM new_inbox_runs WHERE root = ?1")
                .bind(root)
                .fetch_optional(&self.pool)
                .await?
                .map_or_else(Default::default, |r| (r.get(0), r.get(1)));
        // Named from the event's place and what it is about, so that a projection built again makes the same names; a name that is
        // another entry's gets a third word.
        let mut input = root.to_vec();
        input.extend_from_slice(&seq.to_be_bytes());
        input.extend_from_slice(raised.call.as_bytes());
        let taken: Vec<String> = sqlx::query("SELECT name FROM new_inbox")
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|r| r.get(0))
            .collect();
        let name = name_for(&input, &NameOptions::default(), HashSize::Bits64, |c| {
            taken.iter().any(|n| n == c)
        })
        .map_err(|e| sqlx::Error::Protocol(format!("an inbox entry has no name: {e:?}")))?;
        sqlx::query(
            "INSERT OR IGNORE INTO new_inbox (name, root, seq, session, run, call, what, options, until) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )
        .bind(name)
        .bind(root)
        .bind(seq)
        .bind(session)
        .bind(run)
        .bind(&raised.call)
        .bind(ask_text(&raised.tool, &raised.input))
        .bind(raised.options.join("\n"))
        .bind(raised.until.as_second())
        .execute(&self.pool)
        .await?;
        self.changed();
        Ok(())
    }

    /// The ask ended once, as its run says: its entry is marked so, and is not open any more. The first end stands.
    async fn inbox_ended(&self, root: &[u8], at: i64, ended: &AskEnded) -> Result<(), sqlx::Error> {
        sqlx::query(
            "INSERT OR IGNORE INTO new_inbox_marks (name, how, at) \
             SELECT name, ?1, ?2 FROM new_inbox WHERE root = ?3 AND call = ?4",
        )
        .bind(how_word(ended.how))
        .bind(at)
        .bind(root)
        .bind(&ended.call)
        .execute(&self.pool)
        .await?;
        self.changed();
        Ok(())
    }
}
