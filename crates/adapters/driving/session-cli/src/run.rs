//! Run a `session` command against the application.

use cli_support::{Exit, ExitClass};
use std::io::{self, Write};

use coded_diagnostic::Diagnostic;
#[cfg(feature = "purge")]
use std::time::{SystemTime, UNIX_EPOCH};

use ctxloom_presentation::{as_v2, Speaker};
use daemon_api_client::{CallError, ChildWrites, Launch, SessionReads, Written};
#[cfg(feature = "purge")]
use daemon_api_client::{Removed, SessionRemovals};
use daemon_api_contract::notice_report;
use daemon_proto::{v1, v2, Lifted, Lifts, SchemaName};
#[cfg(feature = "purge")]
use reclaim_application::{destroys_held, ReclaimError, SessionHolds};
use serde::Serialize;
#[cfg(feature = "purge")]
use sessions_application::Timestamp;
use sessions_application::REMOVE_VERB;
use sessions_application::{Delivery, State, STATES};
#[cfg(feature = "purge")]
use sessions_application::{DestroysAuthored, DestroysHeld};

use crate::render::{
    conversation_text, listing_text, session_text, transcripts_text, worktrees_text,
};
#[cfg(feature = "purge")]
use crate::{
    render::{prune_text, removal_text, removal_worktrees_text, sweep_text},
    PruneArgs, RemoveArgs,
};
use crate::{
    CliFault, DeliveryWord, ListArgs, Session, SessionVerb, Transcript, TranscriptVerb, Worktrees,
    WorktreesVerb,
};

/// The words that name `session prune` in its refusal and its apply command.
const PRUNE_VERB: &str = "session prune";

/// A command that completed: what its exit adds to its answer.
#[derive(Debug, Default)]
pub struct Done {
    /// A preview that would change something on `--yes` (ruling 153: the
    /// command's exit is the distinguishing success 17, said only under
    /// `--detailed-exitcode`).
    pub would_change: bool,
}

/// A command that did not complete: why and its exit code (the shared
/// [`cli_support::Failure`]).
#[derive(Debug)]
pub struct Failure {
    pub failure: cli_support::Failure,
}

impl Failure {
    /// `cause`, ending the command with its own class's exit.
    pub fn of(cause: impl Diagnostic + ExitClass + 'static) -> Failure {
        let exit = cause.exit();
        Failure::new(cause, exit)
    }

    /// `cause`, ending the command with `exit`.
    pub(crate) fn new(cause: impl Diagnostic + 'static, exit: Exit) -> Failure {
        Failure {
            failure: cli_support::Failure::new(cause, exit),
        }
    }
}

/// Whether `session`'s command is one of the reads the daemon answers
/// (`list`, the bare noun, `search`, `show`: slice 2 step 6; `transcript
/// show`, owner's H3 follow-up, so the flush on the way in runs before it
/// reads; `worktrees`, batch 12: the daemon runs git for it), which [`read`]
/// runs; a destroy ([`is_destroy`]) is the daemon's too.
pub fn is_read(session: &Session) -> bool {
    matches!(
        &session.verb,
        None | Some(SessionVerb::List(_) | SessionVerb::Show(_))
    ) || matches!(
        &session.verb,
        Some(SessionVerb::Transcript(_) | SessionVerb::Worktrees(_))
    )
}

/// Whether `session`'s command is a destroy (`remove`, one session or a sweep: owner,
/// 2026-11-12) or `prune`. Both builds show them; a `purge` build runs it with [`destroy`] on the daemon, and
/// the default build refuses it ([`not_in_this_build`]).
pub fn is_destroy(session: &Session) -> bool {
    matches!(
        &session.verb,
        Some(SessionVerb::Remove(_) | SessionVerb::Prune(_))
    )
}

/// The refusal of a destroy in the default build, said before the daemon is asked anything:
/// the verb is shown, and refused with a typed diagnostic. None for any other command. The
/// `purge` build never asks it; the answer itself holds no destroying code.
pub fn not_in_this_build(session: &Session) -> Option<Failure> {
    let verb = match &session.verb {
        Some(SessionVerb::Remove(_)) => REMOVE_VERB,
        Some(SessionVerb::Prune(_)) => PRUNE_VERB,
        _ => return None,
    };
    Some(Failure::of(CliFault::NotInThisBuild {
        verb: verb.to_string(),
    }))
}

/// Run `session`'s destroy ([`is_destroy`]) on the daemon's client
/// `removals`, writing its answer to `out`; each session it destroys, or
/// plans to, has its hold in this process's `holds` warned of, and once
/// destroyed discarded (s4-Q14, H4: the hold is the client's).
#[cfg(feature = "purge")]
pub fn destroy<R: SessionRemovals>(
    session: &Session,
    removals: &R,
    holds: &dyn SessionHolds,
    asking: &dyn crate::Asking,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        match &session.verb {
            Some(SessionVerb::Remove(args)) => match &args.harp {
                Some(harp) => {
                    remove(removals, (holds, asking), harp, args, speaker, (out, err)).await
                }
                // Neither a session nor an age is the configured age's.
                None => {
                    let ask = Sweep {
                        all_projects: args.all,
                        age: args.older_than.as_deref(),
                        yes: args.yes,
                    };
                    sweep(removals, holds, &ask, speaker, (out, err)).await
                }
            },
            Some(SessionVerb::Prune(args)) => {
                prune(removals, holds, args, speaker, (out, err)).await
            }
            _ => unreachable!("only a destroy: session_cli::is_destroy"),
        }
    })
}

/// Whether `session`'s command is a child verb (`launch`, `send`, `clear`,
/// `close`: slice 4 U3), which [`child`] runs as the user.
pub fn is_child(session: &Session) -> bool {
    matches!(
        session.verb,
        Some(
            SessionVerb::Launch(_)
                | SessionVerb::Send(_)
                | SessionVerb::Clear(_)
                | SessionVerb::Close(_)
                | SessionVerb::Stop(_)
                | SessionVerb::Restart(_)
                | SessionVerb::Keep(_)
                | SessionVerb::Title(_)
        )
    )
}

/// Run `session`'s child verb ([`is_child`]) on the user's `writes`,
/// writing its answer to `out`: the target as the daemon has it after
/// (`--format json`: its `ctxloom.v2` `GetSessionResponse`), or in text what was done.
pub fn child<W: ChildWrites>(
    session: &Session,
    writes: &W,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    let (written, line) = runtime.block_on(child_verb(session, writes))?;
    // A json answer is the session alone: a close that changed nothing is
    // said beside it, as the text says it on its line.
    if speaker.structured() && is_close(session) && !written.applied {
        let harp = harp_of(&written.session.name).to_string();
        speaker.notice(&crate::error::AlreadyClosed { harp }, err);
    }
    answer::<v2::GetSessionResponse>(speaker, out, &written.session, |out| {
        writeln!(out, "{line}")
    })?;
    Ok(Done::default())
}

/// Run `session`'s child verb on `writes`: what the daemon answered, and the
/// line that says what was done.
async fn child_verb<W: ChildWrites>(
    session: &Session,
    writes: &W,
) -> Result<(Written, String), Failure> {
    match &session.verb {
        Some(SessionVerb::Launch(args)) => {
            let launch = Launch {
                owner: Some(args.owner.clone()),
                harp: args.name.clone(),
                engine: args.engine.clone().unwrap_or_default(),
                agent: args.agent.clone().unwrap_or_default(),
                task: args.task.clone().unwrap_or_default(),
                project: args.project.clone(),
                title: args.title.clone(),
                runtime: args.runtime.clone(),
                workspace: args.workspace.clone(),
            };
            let written = writes.launch(&launch).await.map_err(call_failure)?;
            let said = match written.applied {
                true => format!("launched, a child of {}", args.owner),
                false => format!("already launched, a child of {}", args.owner),
            };
            Ok(said_of(written, &said))
        }
        Some(SessionVerb::Send(args)) => {
            let written = writes
                .send_as(
                    &args.harp,
                    delivery(args.delivery),
                    &args.text,
                    args.id.as_deref(),
                )
                .await
                .map_err(call_failure)?;
            let said = sent_said(&written, delivery(args.delivery));
            Ok(said_of(written, &said))
        }
        Some(SessionVerb::Clear(args)) => {
            let written = writes.clear(&args.harp).await.map_err(call_failure)?;
            let said = recorded(&written);
            Ok(said_of(written, &said))
        }
        Some(SessionVerb::Close(args)) => {
            let written = writes.close(&args.harp).await.map_err(call_failure)?;
            let said = match written.applied {
                true => "closed".to_string(),
                false => "already closed".to_string(),
            };
            Ok(said_of(written, &said))
        }
        Some(SessionVerb::Stop(args)) => {
            let written = writes.stop(&args.harp).await.map_err(call_failure)?;
            let said = match written.applied {
                true => "its run asked to stop".to_string(),
                false => "no run of it to stop".to_string(),
            };
            Ok(said_of(written, &said))
        }
        Some(SessionVerb::Restart(args)) => {
            let written = writes
                .restart(&args.harp, &args.note)
                .await
                .map_err(call_failure)?;
            let said = match written.applied {
                    true => "a restart asked: its engine is restarted, resuming its conversation, once its turn ends".to_string(),
                    false => "a restart is asked already".to_string(),
                };
            Ok(said_of(written, &said))
        }
        // `keep`, `title` and the retitle (ONE WRITER: commands sent to
        // the daemon as the user, each under an id minted for the call);
        // each says the harp it was given, a full name as its harp.
        Some(SessionVerb::Keep(args)) => {
            let kept = !args.undo;
            let harp = harp_of(&args.harp);
            let written = writes.keep(&args.harp, kept).await.map_err(call_failure)?;
            let line = if kept {
                format!("{harp} is marked keep: its transcript is kept at any age")
            } else {
                format!("{harp} is no longer marked keep: its transcript is reclaimable once session_transcript_retention has passed since it ended")
            };
            Ok((written, line))
        }
        Some(SessionVerb::Title(args)) => {
            let harp = harp_of(&args.harp);
            match &args.text {
                Some(title) => {
                    let written = writes
                        .title(&args.harp, title)
                        .await
                        .map_err(call_failure)?;
                    Ok((written, format!("{harp}: titled {title:?}")))
                }
                None => {
                    let written = writes.retitle(&args.harp).await.map_err(call_failure)?;
                    let line = format!(
                        "{harp}: retitle requested; the titler's answer replaces its title"
                    );
                    Ok((written, line))
                }
            }
        }
        _ => unreachable!("only a child verb: session_cli::is_child"),
    }
}

/// A write and the line that says it: the session's harp, then `said`.
fn said_of(written: Written, said: &str) -> (Written, String) {
    let line = format!("{}: {said}", harp_of(&written.session.name));
    (written, line)
}

/// A refusal to lift the served message to `ctxloom.v2`.
pub(crate) fn lift_failure(e: Lifted) -> Failure {
    fault(CliFault::Output {
        ext_err_txt: e.to_string(),
    })
}

/// `served` as the document of `ctxloom.v2`'s `V`, whole, or its `text`.
pub(crate) fn answer<V>(
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    served: &V::V1,
    text: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Result<(), Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    wrote(speaker.answer(out, &as_v2::<V>(served).map_err(lift_failure)?, text))
}

/// Whether `session`'s command is `close`.
fn is_close(session: &Session) -> bool {
    matches!(session.verb, Some(SessionVerb::Close(_)))
}

/// What a message or a clear came to, said.
fn recorded(written: &Written) -> String {
    match written.applied {
        true => format!("{} recorded", written.id),
        false => format!("{} already recorded", written.id),
    }
}

/// What a send came to, said: recorded, and what it was lowered to when the
/// target's engine could not honour `asked` exactly.
fn sent_said(written: &Written, asked: Delivery) -> String {
    match written.lowered_from(sessions_application::delivery_word(asked)) {
        Some(lowered) => format!("{}, lowered to {lowered}", recorded(written)),
        None => recorded(written),
    }
}

/// The harp a session's resource name ends with.
fn harp_of(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// A delivery word, as the domain's.
fn delivery(word: DeliveryWord) -> Delivery {
    match word {
        DeliveryWord::Wake => Delivery::Wake,
        DeliveryWord::Steer => Delivery::Steer,
        DeliveryWord::Urgent => Delivery::Urgent,
        DeliveryWord::Interrupt => Delivery::Interrupt,
    }
}

/// Run `session`'s read ([`is_read`]) on the daemon's client `reads`,
/// writing its answer to `out`.
pub fn read<R: SessionReads>(
    session: &Session,
    reads: &R,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        match &session.verb {
            Some(SessionVerb::List(args)) => list(reads, args, speaker, out).await,
            Some(SessionVerb::Show(args)) => {
                let mut shown = reads
                    .get_session(&args.harp, args.verbose)
                    .await
                    .map_err(call_failure)?;
                // The failure's notice is its code and args on the wire; its
                // words are the catalog's, said here at the edge.
                if let Some(notice) = shown
                    .last_failure
                    .as_mut()
                    .and_then(|failure| failure.notice.as_mut())
                {
                    notice.text = speaker.message(&notice_report(notice));
                }
                answer::<v2::GetSessionResponse>(speaker, out, &shown, |out| {
                    session_text(&shown, out)
                })?;
                Ok(Done::default())
            }
            Some(SessionVerb::Worktrees(worktrees)) => {
                worktree_verb(reads, worktrees, speaker, out).await
            }
            Some(SessionVerb::Transcript(Transcript {
                verb: Some(TranscriptVerb::Show(args)),
            })) => {
                let read = reads
                    .get_transcript(&args.harp)
                    .await
                    .map_err(call_failure)?;
                // One entry's document a line (`ctxloom.v2.LogEntry`), the
                // entries of the served transcript's `ctxloom.v2` form.
                match speaker.structured() {
                    false => wrote(conversation_text(&read.entries, out))?,
                    true => as_v2::<v2::GetTranscriptResponse>(&read)
                        .map_err(lift_failure)?
                        .transcript
                        .unwrap_or_default()
                        .entries
                        .iter()
                        .try_for_each(|entry| wrote(speaker.answer(out, entry, |_| Ok(()))))?,
                }
                Ok(Done::default())
            }
            // `transcript list`, and the bare `transcript`: the daemon's
            // listing, each session with whether its events hold a transcript.
            Some(SessionVerb::Transcript(Transcript { verb })) => {
                let (all, harp) = match verb {
                    Some(TranscriptVerb::List(args)) => (args.all, args.harp.as_deref()),
                    _ => (false, None),
                };
                transcript_list(reads, all, harp, speaker, out).await
            }
            // The bare noun lists; any other verb is no read.
            _ => list(reads, &ListArgs::default(), speaker, out).await,
        }
    })
}

/// A call to the daemon that came to nothing: its diagnostic and its exit.
pub(crate) fn call_failure(error: CallError) -> Failure {
    let exit = error.exit();
    let refusals = error.refusals();
    let mut failure = Failure::new(error, exit);
    failure.failure = failure.failure.with_refusals(refusals);
    failure
}

/// A `--state` word as the state the daemon's API names (none: any).
fn api_state(word: Option<&String>) -> Result<v1::session::State, Failure> {
    Ok(match state_of(word)? {
        None => v1::session::State::Unspecified,
        Some(State::Live) => v1::session::State::Live,
        Some(State::Ended) => v1::session::State::Ended,
        Some(State::Unknown) => v1::session::State::Unknown,
    })
}

/// A listing the daemon answered, in the speaker's format: its proto3 JSON
/// (ruling 146), or the table.
fn listing(
    listed: &v1::ListSessionsResponse,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    answer::<v2::ListSessionsResponse>(speaker, out, listed, |out| {
        listing_text(&listed.sessions, out)
    })?;
    Ok(Done::default())
}

/// A fault of the command line itself.
pub(crate) fn fault(fault: CliFault) -> Failure {
    let exit = fault.exit();
    Failure::new(fault, exit)
}

/// The answer written, or why it could not be.
pub(crate) fn wrote(written: io::Result<()>) -> Result<(), Failure> {
    written.map_err(|e| {
        fault(CliFault::Output {
            ext_err_txt: e.to_string(),
        })
    })
}

/// A `--state` word as a state; the word that is none is refused before
/// anything is asked.
fn state_of(word: Option<&String>) -> Result<Option<State>, Failure> {
    let Some(word) = word else { return Ok(None) };
    State::parse(word).map(Some).ok_or_else(|| {
        fault(CliFault::BadState {
            value: word.clone(),
            states: STATES.join(", "),
        })
    })
}

/// `session worktrees ...`: the project's scratch checkouts the daemon
/// listed, each with the verdict a reap would give it. Nothing is removed by
/// this verb: `session remove` takes a session's with it, and the daemon is
/// the one writer of them.
async fn worktree_verb<R: SessionReads>(
    reads: &R,
    worktrees: &Worktrees,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let harp = match &worktrees.verb {
        None => None,
        Some(WorktreesVerb::List(args)) => args.harp.as_deref(),
    };
    let listed = reads.worktrees(harp).await.map_err(call_failure)?;
    answer::<v2::ListWorktreesResponse>(speaker, out, &listed, |out| {
        worktrees_text(&listed.worktrees, out)
    })?;
    Ok(Done::default())
}

async fn list<R: SessionReads>(
    reads: &R,
    args: &ListArgs,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let state = api_state(args.state.as_ref())?;
    // Words ask for the sessions that match them all; none, every session.
    let listed = if args.query.is_empty() {
        reads
            .list_sessions(args.all, state, args.oneshots, args.ended)
            .await
    } else {
        reads
            .search_sessions(
                args.query.clone(),
                args.all,
                state,
                args.oneshots,
                args.ended,
            )
            .await
    }
    .map_err(call_failure)?;
    listing(&listed, speaker, out)
}

/// `session remove`: the destroy (owner ruling 98, the purge
/// feature's), which the DAEMON runs (owner, 2026-11-12): reported, and
/// applied on `--yes`. A refused removal prints its plan, then fails.
#[cfg(feature = "purge")]
async fn remove<R: SessionRemovals>(
    removals: &R,
    (holds, asking): (&dyn SessionHolds, &dyn crate::Asking),
    harp: &str,
    args: &RemoveArgs,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    let mut removed = removals
        .delete_session(harp, args.yes, args.even_if_live)
        .await
        .map_err(call_failure)?;
    // At her terminal (step 10c U11), the preview's confirmation is asked
    // there, and her yes is the apply of what it showed: its tag, and her
    // answer. A no, or no terminal, leaves the preview.
    let mut answered = false;
    if let (false, true, Removed::Done(plan)) = (args.yes, asking.is_terminal(), &removed) {
        if let Some((id, question)) = confirmation(&plan.needs) {
            if asking.confirm(question) {
                let answers = vec![v1::Answer {
                    need_id: id.to_string(),
                    answer: Some(v1::answer::Answer::Confirmed(true)),
                }];
                let etag = plan.etag.clone();
                removed = removals
                    .apply_removal(harp, args.even_if_live, &etag, answers)
                    .await
                    .map_err(call_failure)?;
                answered = true;
            }
        }
    }
    let (plan, why) = match removed {
        Removed::Done(plan) => (plan, None),
        Removed::Refused { plan, why } => (plan, Some(why)),
    };
    // The session's own refusal reached no worktree; a worktree's names them.
    let worktrees = plan
        .worktrees
        .as_ref()
        .filter(|w| !w.worktrees.is_empty())
        .filter(|_| !matches!(why, Some(daemon_api_client::RemovalRejection::Session(_))));
    let mut done = Done::default();
    let mut held_error = None;
    if why.is_none() {
        // Owner ruling 104: what a person wrote goes with the session, so it
        // is named first, a warning and never a refusal; a refused removal
        // destroys nothing, so it warns of nothing.
        if !plan.authored.is_empty() {
            speaker.notice(
                &DestroysAuthored {
                    harp: harp.to_string(),
                    files: plan.authored.join(", "),
                },
                err,
            );
        }
        // s4-Q14, H-Q8 (a): what its hold keeps goes with it too, warned of
        // the same way; an applied destroy then discards it. A hold that
        // cannot be read or discarded fails the command after the answer is
        // written: the removal was made.
        match destroys_held(holds, &plan.name, plan.applied == Some(true)) {
            Ok(Some(held)) => speaker.notice(
                &DestroysHeld {
                    harp: harp.to_string(),
                    facts: held.facts,
                    set_aside: held.set_aside,
                },
                err,
            ),
            Ok(None) => {}
            Err(error) => held_error = Some(hold_failure(error)),
        }
        if !args.yes && !answered {
            // Not refused, so `--yes` would destroy the session.
            done.would_change = true;
            let flag = if args.even_if_live {
                " --even-if-live"
            } else {
                ""
            };
            speaker.previewed(
                &format!("ctxloom {REMOVE_VERB} --session {harp} --yes{flag}"),
                err,
            );
        }
    }
    let text = |out: &mut dyn Write| {
        removal_text(&plan, out).and_then(|()| match &worktrees {
            Some(report) => removal_worktrees_text(report, out),
            None => Ok(()),
        })
    };
    // A refused removal prints its plan and fails: one document, the plan its
    // value and the refusal its error.
    let failure = match (why, held_error) {
        (Some(why), _) => Some(Failure::new(why, Exit::REFUSED)),
        (None, error) => error,
    };
    match failure {
        Some(failure) => {
            wrote(speaker.answer_failed(
                (out, err),
                &as_v2::<v2::DeleteSessionResponse>(&plan).map_err(lift_failure)?,
                &failure.failure,
                text,
            ))?;
            Err(failure)
        }
        None => {
            answer::<v2::DeleteSessionResponse>(speaker, out, &plan, text)?;
            Ok(done)
        }
    }
}

/// A removal preview's Confirm need: its id and its question.
#[cfg(feature = "purge")]
fn confirmation(needs: &[v1::Need]) -> Option<(&str, &str)> {
    needs.iter().find_map(|need| match &need.kind {
        Some(v1::need::Kind::Confirm(confirm)) => Some((need.id.as_str(), confirm.text.as_str())),
        _ => None,
    })
}

/// `session remove`'s age flag.
#[cfg(feature = "purge")]
const AGE_FLAG: &str = "--older-than";

/// A sweep as asked, by `session remove` with no session named.
#[cfg(feature = "purge")]
struct Sweep<'a> {
    all_projects: bool,
    /// The purge age asked; none, the configured one.
    age: Option<&'a str>,
    yes: bool,
}

/// `session remove` with no session named: every session's fate reported by
/// the daemon, and with `--yes` acted on
/// there (a destroy: the purge feature's). An age that is none is
/// refused here, naming its flag, before the daemon is asked.
#[cfg(feature = "purge")]
async fn sweep<R: SessionRemovals>(
    removals: &R,
    holds: &dyn SessionHolds,
    args: &Sweep<'_>,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    if let Some(age) = args.age {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let now = Timestamp {
            seconds: now,
            nanos: 0,
        };
        reclaim_application::parse_age(AGE_FLAG, age, now).map_err(reclaim_failure)?;
    }
    let report = removals
        .sweep_sessions(args.all_projects, args.age.map(str::to_string), args.yes)
        .await
        .map_err(call_failure)?;
    let mut done = Done::default();
    // Owner ruling 104: each destroy that takes a person's files warns of
    // them, as `session remove` does.
    for row in report.rows.iter().filter(|row| !row.authored.is_empty()) {
        speaker.notice(
            &DestroysAuthored {
                harp: row.harp.clone(),
                files: row.authored.join(", "),
            },
            err,
        );
    }
    // s4-Q14, H-Q8 (a): each session it destroys, or plans to, has its
    // hold warned of; each destroyed has it discarded, before a failed
    // row fails the command.
    let mut held_error = None;
    for removal in &report.sessions {
        match destroys_held(holds, &removal.name, removal.applied == Some(true)) {
            Ok(Some(held)) => speaker.notice(
                &DestroysHeld {
                    harp: removal.harp.clone(),
                    facts: held.facts,
                    set_aside: held.set_aside,
                },
                err,
            ),
            Ok(None) => {}
            Err(error) => {
                held_error = Some(hold_failure(error));
                break;
            }
        }
    }
    let counts = report.counts.unwrap_or_default();
    if !args.yes {
        done.would_change = counts.planned > 0;
        let age = args
            .age
            .map(|age| format!(" {AGE_FLAG} {age}"))
            .unwrap_or_default();
        let all = if args.all_projects { " --all" } else { "" };
        speaker.previewed(&format!("ctxloom {REMOVE_VERB}{all}{age} --yes"), err);
    }
    let text = |out: &mut dyn Write| sweep_text(&report, out);
    // A sweep with a hold it could not read, or rows that failed while it
    // acted, is its report and the failure it ends in, in one document.
    let failure = held_error.or_else(|| {
        (args.yes && counts.failed > 0).then(|| {
            fault(CliFault::SweepFailed {
                count: counts.failed,
            })
        })
    });
    match failure {
        Some(failure) => {
            wrote(speaker.answer_failed(
                (out, err),
                &as_v2::<v2::SweepSessionsResponse>(&report).map_err(lift_failure)?,
                &failure.failure,
                text,
            ))?;
            Err(failure)
        }
        None => {
            answer::<v2::SweepSessionsResponse>(speaker, out, &report, text)?;
            Ok(done)
        }
    }
}

/// `session prune`: each session whose data directory the daemon finds gone, reported, and with
/// `--yes` destroyed there (a destroy: the purge feature's). Each session it destroys, or plans to,
/// has its hold warned of, and each destroyed has it discarded. A session the daemon refused (a run
/// still open) ends the command in `session-cli-prune-refused` once the report is printed.
#[cfg(feature = "purge")]
async fn prune<R: SessionRemovals>(
    removals: &R,
    holds: &dyn SessionHolds,
    args: &PruneArgs,
    speaker: &Speaker<'_>,
    (out, err): (&mut dyn Write, &mut dyn Write),
) -> Result<Done, Failure> {
    let report = removals
        .prune_sessions(args.all, args.yes)
        .await
        .map_err(call_failure)?;
    let mut held_error = None;
    for row in report
        .sessions
        .iter()
        .filter(|row| row.verdict != "refused")
    {
        match destroys_held(holds, &row.name, row.verdict == "pruned") {
            Ok(Some(held)) => speaker.notice(
                &DestroysHeld {
                    harp: row.harp.clone(),
                    facts: held.facts,
                    set_aside: held.set_aside,
                },
                err,
            ),
            Ok(None) => {}
            Err(error) => {
                held_error = Some(hold_failure(error));
                break;
            }
        }
    }
    let planned = report.sessions.iter().any(|row| row.verdict == "planned");
    let refused = report
        .sessions
        .iter()
        .filter(|row| row.verdict == "refused")
        .count() as u64;
    let mut done = Done::default();
    if !args.yes {
        done.would_change = planned;
        let all = if args.all { " --all" } else { "" };
        speaker.previewed(&format!("ctxloom {PRUNE_VERB}{all} --yes"), err);
    }
    let text = |out: &mut dyn Write| prune_text(&report, out);
    let failure = held_error.or_else(|| {
        (args.yes && refused > 0).then(|| fault(CliFault::PruneRefused { count: refused }))
    });
    match failure {
        Some(failure) => {
            wrote(speaker.answer_failed(
                (out, err),
                &as_v2::<v2::PruneSessionsResponse>(&report).map_err(lift_failure)?,
                &failure.failure,
                text,
            ))?;
            Err(failure)
        }
        None => {
            answer::<v2::PruneSessionsResponse>(speaker, out, &report, text)?;
            Ok(done)
        }
    }
}

/// A hold this process could not read or discard: a failure (32), never a
/// quiet leftover.
#[cfg(feature = "purge")]
fn hold_failure(error: reclaim_application::HoldError) -> Failure {
    Failure::new(error, Exit::FAILED)
}

/// A reclaim use case's failure: its diagnostic and exit code.
#[cfg(feature = "purge")]
fn reclaim_failure(error: ReclaimError) -> Failure {
    let exit = error.exit();
    Failure::new(error, exit)
}

/// `session transcript list`: the sessions the daemon lists, each with
/// whether its events hold a transcript and its size; `harp` restricts it
/// to one session, which must be one the daemon lists.
async fn transcript_list<R: SessionReads>(
    reads: &R,
    all: bool,
    harp: Option<&str>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    let mut listed = reads.list_transcripts(all).await.map_err(call_failure)?;
    // One session asked for must be one the daemon lists; the message then
    // holds that session alone.
    if let Some(asked) = harp {
        listed
            .sessions
            .retain(|session| harp_of(&session.name) == asked);
        if listed.sessions.is_empty() {
            return Err(call_failure(CallError::Refused(
                daemon_api_client::Rejection::Api(
                    daemon_api_client::ApiRejection::SessionNotFound {
                        name: asked.to_string(),
                    },
                ),
            )));
        }
    }
    let rows: Vec<&v1::Session> = listed.sessions.iter().collect();
    answer::<v2::ListSessionsResponse>(speaker, out, &listed, |out| transcripts_text(&rows, out))?;
    Ok(Done::default())
}

#[cfg(test)]
#[path = "run.test.rs"]
mod tests;
