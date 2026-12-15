//! The `session` and `hook` commands mounted on the command line: the
//! sessions use cases over their default adapters, and the engines'
//! callbacks, run as the extension's nouns.

use cli_support::Exit;
use std::io::Write;
use std::sync::Arc;

use clap::{ArgMatches, Command, FromArgMatches};
use coded_diagnostic::Diagnostic;
use ctxloom_cli::{shaped, Call, CliError, Failure};
use ctxloom_presentation::Speaker;
use presentation::Catalog;

use crate::capture::DaemonReach;
use crate::{Commands, HoldingRecording, HookRecording, HookSink, RunIds, Wiring};

/// The deck noun (DRAFT): a client of the daemon's `WatchTop`.
pub const DECK_NOUN: &str = "deck";
/// The noun engines call back by: the one that is a hook.
pub(crate) const HOOK_NOUN: &str = "hook";

/// The nouns, shaped like the command line's own.
pub fn nouns() -> Vec<Command> {
    vec![
        shaped(session_cli::noun()),
        shaped(hook_cli::noun()),
        shaped(session_cli::deck_noun()),
    ]
}

/// The person at `ctxloom deck`'s screen answering an ask: what `session
/// answer` does.
struct DeckAnswering<'a, A> {
    /// The daemon's caller, made when the first answer is given: `deck`
    /// starts no daemon and makes no project, so nothing reaches one before.
    answers: std::cell::OnceCell<Result<A, String>>,
    make: &'a dyn Fn() -> Result<A, String>,
    catalog: &'a Catalog,
    runtime: tokio::runtime::Runtime,
}

impl<
        A: daemon_api_client::ApprovalAnswers
            + daemon_api_client::ChildWrites
            + daemon_api_client::AgentDescriptions,
    > DeckAnswering<'_, A>
{
    /// The daemon's caller, made at the first answer.
    fn answers_of(&self) -> Result<&A, String> {
        match self.answers.get_or_init(|| (self.make)()) {
            Ok(answers) => Ok(answers),
            Err(why) => Err(why.clone()),
        }
    }
}

impl<
        A: daemon_api_client::ApprovalAnswers
            + daemon_api_client::ChildWrites
            + daemon_api_client::AgentDescriptions,
    > session_cli::DeckAnswers for DeckAnswering<'_, A>
{
    fn agent_descriptions(&self, project: &str) -> Result<Vec<(String, String)>, String> {
        let answers = self.answers_of()?;
        self.runtime
            .block_on(answers.agent_descriptions(project))
            .map_err(|error| self.catalog.message(&error))
    }

    fn describe_agent(
        &self,
        project: &str,
        agent: &str,
        description: &str,
    ) -> Result<String, String> {
        let answers = self.answers_of()?;
        self.runtime
            .block_on(answers.describe(project, agent, description))
            .map_err(|error| self.catalog.message(&error))?;
        Ok(format!("described {agent}"))
    }

    // The session verbs of the screen are the CLI's, each ONE call of the
    // daemon's client (`ChildWrites`): no work of this process but the words.
    fn send(&self, session: &str, delivery: &str, text: &str) -> Result<String, String> {
        let delivery = daemon_api_client::delivery_of(delivery).ok_or_else(|| {
            format!("{delivery} is no delivery: wake, steer, urgent or interrupt")
        })?;
        let answers = self.answers_of()?;
        let written = self
            .runtime
            .block_on(answers.send_as(session, delivery, text, None))
            .map_err(|error| self.catalog.message(&error))?;
        Ok(match written.applied {
            true => format!("{} recorded", written.id),
            false => format!("{} already recorded", written.id),
        })
    }

    fn title(&self, session: &str, title: &str) -> Result<String, String> {
        let answers = self.answers_of()?;
        let written = self
            .runtime
            .block_on(answers.title(session, title))
            .map_err(|error| self.catalog.message(&error))?;
        Ok(match written.applied {
            true => format!("titled {title:?}"),
            false => "already titled so".to_string(),
        })
    }

    fn retitle(&self, session: &str) -> Result<String, String> {
        let answers = self.answers_of()?;
        self.runtime
            .block_on(answers.retitle(session))
            .map_err(|error| self.catalog.message(&error))?;
        Ok("retitle requested: the titler's answer replaces the title".to_string())
    }

    fn close(&self, session: &str) -> Result<String, String> {
        let answers = self.answers_of()?;
        let written = self
            .runtime
            .block_on(answers.close(session))
            .map_err(|error| self.catalog.message(&error))?;
        Ok(match written.applied {
            true => "closed".to_string(),
            false => "already closed".to_string(),
        })
    }

    fn stop(&self, session: &str) -> Result<String, String> {
        let answers = self.answers_of()?;
        let written = self
            .runtime
            .block_on(answers.stop(session))
            .map_err(|error| self.catalog.message(&error))?;
        Ok(match written.applied {
            true => "its run asked to stop".to_string(),
            false => "no run of it to stop".to_string(),
        })
    }

    fn answer(&self, ask: &daemon_proto::v1::Approval, option: &str) -> Result<String, String> {
        let ask_id = daemon_api_client::ask_of(ask).to_string();
        let answers = self.answers_of()?;
        // Nothing is written first: claude keeps an `allow-always`'s rule
        // itself, from the answer the engine is given.
        match self.runtime.block_on(answers.answer(ask, option, "")) {
            Ok(_) => Ok(format!("{ask_id}: answered {option}")),
            Err(error) => Err(match daemon_api_client::settled_of(&error) {
                Some(how) => format!("{ask_id} was already settled, {how}"),
                None => self.catalog.message(&error),
            }),
        }
    }
}

/// Whether `line`, what she typed at a `[y/N]` question, is a yes: `y` or
/// `yes`, in any case; anything else, a bare Enter too, is a no.
pub(crate) fn said_yes(line: &str) -> bool {
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// The user's login as this process's environment says it (`USER`, else
/// `LOGNAME`, else Windows' `USERNAME`): the actor a trust is recorded with
/// (one principal; nothing stamps yet, D13). None said, empty.
pub fn user_login(env: &process_env::EnvSnapshot) -> String {
    ["USER", "LOGNAME", "USERNAME"]
        .iter()
        .find_map(|name| {
            env.non_empty(name)
                .map(|v| v.to_string_lossy().into_owned())
        })
        .unwrap_or_default()
}

/// `noun`'s own matches.
fn matches_of<'a>(call: &Call<'a>, noun: &str) -> &'a ArgMatches {
    call.matches
        .subcommand_matches(noun)
        .unwrap_or_else(|| unreachable!("the line named {noun}"))
}

/// A failure of the command line itself: exit 32.
fn failed(cause: Box<dyn Diagnostic>) -> Failure {
    Failure::boxed(cause, Exit::FAILED)
}

/// A hook the service refused (an engine the registry does not know, a
/// payload its codec cannot read): a decline, exit 48 (ruling 152).
fn declined(cause: Box<dyn Diagnostic>) -> Failure {
    Failure::boxed(cause, Exit::REFUSED)
}

/// The records the outbox of the session `CTXLOOM_SESSION` names holds,
/// counted from the local spool without a lock, a write or a daemon. 0
/// where the session is unnamed, there is no home or the hold cannot be
/// read: the statusline must never break the engine's screen.
fn held_in_outbox(env: &Arc<process_env::EnvSnapshot>) -> u32 {
    use run_ports::HeldFacts;
    let Some(name) = env.utf8(run_ports::SESSION_VARIABLE) else {
        return 0;
    };
    let Ok(session) = sessions::SessionName::parse(name) else {
        return 0;
    };
    let Ok(wiring) = crate::Wiring::new(Arc::clone(env)) else {
        return 0;
    };
    let spool = fact_spool::Spool::at_home(wiring.fs(), wiring.home());
    let root = uuid::Uuid::from_bytes(*session.id().as_bytes());
    spool
        .count(&root)
        .map_or(0, |held| u32::try_from(held).unwrap_or(u32::MAX))
}

impl Commands {
    /// `session ...`: the command run on the sessions use cases, its notices
    /// and dead letters said beside its answer.
    pub fn session(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        self.session_on_use_cases(call, speaker, out, err)
    }

    /// `project trust ...` (step 8 U1): the user's verdict on this project's own
    /// settings, through her daemon, asked at her terminal.
    pub fn trust(
        &mut self,
        project: &ArgMatches,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let command = session_cli::Trust::from_arg_matches(project)
            .unwrap_or_else(|e| unreachable!("clap parsed it: {e}"));
        let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
        let caller = crate::daemon::child_caller(&wiring, &self.version)?;
        let asking = crate::interview::StdTerminal::new(&self.env);
        let user = user_login(&self.env);
        let ran = session_cli::trust(&command, &caller, &user, &asking, speaker, (out, err));
        said(ran)
    }

    /// `project list`: the projects the user trusts now, through her daemon.
    pub fn trusted(
        &mut self,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
        let caller = crate::daemon::child_caller(&wiring, &self.version)?;
        let home = (self.env.non_empty("HOME"))
            .map(|home| home.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ran = session_cli::trusted(&caller, &home, speaker, out);
        let _ = err;
        said(ran)
    }

    /// `home-write ...`: the home write set a run is enqueued with, listed and
    /// narrowed through her daemon.
    pub fn home_write(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let verb = session_cli::home_write_verb(matches_of(call, session_cli::HOME_WRITE_NOUN));
        let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
        let caller = crate::daemon::user_caller(&wiring, &self.version);
        said(session_cli::home_write(&verb, &caller, speaker, out))
    }

    /// How `deck` draws: the caller's environment decides colour and glyphs;
    /// the screen's clock is ahead of the system's by the span
    /// `CTXLOOM_TEST_CLOCK_OFFSET` names (under `test-support`, as every
    /// ctxloom clock is), so a scenario reads a timer of hours with no
    /// waiting. A value that is no span is refused.
    fn look(&self) -> Result<session_cli::Look, Failure> {
        let mut look = session_cli::Look::of(|name| {
            self.env
                .non_empty(name)
                .map(|value| value.to_string_lossy().into_owned())
        });
        let offset = crate::daemon::clock_offset(&self.env)
            .map_err(|cause| Failure::new(cause, Exit::REFUSED))?;
        look.ahead = i64::try_from(offset.as_secs()).unwrap_or(i64::MAX);
        Ok(look)
    }

    /// `deck ...` (DRAFT): what the daemon hosts, live, through her daemon's
    /// `WatchTop`; it starts no daemon and waits for one.
    pub fn deck(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let command = session_cli::Deck::from_arg_matches(matches_of(call, DECK_NOUN))
            .unwrap_or_else(|e| unreachable!("clap parsed it: {e}"));
        let format = speaker.format();
        let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
        let terminal = crate::interview::StdTerminal::new(&self.env);
        let source = crate::deck::DaemonDeck::new(&wiring, &self.version).map_err(failed)?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| {
                failed(Box::new(CliError::Output {
                    detail: e.to_string(),
                }))
            })?;
        let make = || {
            crate::daemon::approvals_caller(&wiring, &self.version)
                .map_err(|failure| speaker.message(&*failure.cause))
        };
        let answering = DeckAnswering {
            answers: std::cell::OnceCell::new(),
            make: &make,
            catalog: speaker,
            runtime,
        };
        // A screen asked for where none can be drawn is refused: the format
        // that was asked for is what could not be served.
        let on_terminal = session_cli::Asking::is_terminal(&terminal);
        if let Err(refusal) = session_cli::needs_terminal(format, on_terminal) {
            return Err(Failure::new(refusal, Exit::REFUSED));
        }
        let ran = session_cli::deck(
            &command,
            &source,
            &answering,
            speaker,
            (
                session_cli::Asking::is_terminal(&terminal),
                crate::interview::deck_terminal(&self.env),
                self.look()?,
            ),
            out,
        );
        let _ = err;
        said(ran)
    }

    /// `session ...` on the sessions use cases, which [`Commands::session`]
    /// closes after.
    fn session_on_use_cases(
        &mut self,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        let command = session_cli::Session::from_arg_matches(matches_of(call, "session"))
            .unwrap_or_else(|e| unreachable!("clap parsed it: {e}"));
        // A destroy is shown in every build and run by the `purge` one alone: the default build
        // refuses it here, before a home is opened or the daemon is asked anything.
        #[cfg(not(feature = "purge"))]
        if let Some(refused) = session_cli::not_in_this_build(&command) {
            return said(Err(refused));
        }
        // The reads and the destroy are the daemon's (slice 2 step 6): this
        // process opens no store for them.
        let ran = match () {
            () if session_cli::is_read(&command) => {
                let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
                let client = crate::daemon::client(&wiring, &self.version);
                session_cli::read(&command, &client, speaker, out)
            }
            () if session_cli::is_asks(&command) => {
                // The asks are the daemon's (step 8 U4).
                let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
                let caller = crate::daemon::approvals_caller(&wiring, &self.version)?;
                session_cli::asks(&command, &caller, speaker, out)
            }
            () if session_cli::is_child(&command) => {
                // The child verbs are the user's writes through the daemon's
                // coordinator (slice 4 U3): this process opens no store for them.
                let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
                let caller = crate::daemon::child_caller(&wiring, &self.version)?;
                session_cli::child(&command, &caller, speaker, (out, err))
            }
            // A destroy is the `purge` build's alone: the default build refused it above and
            // holds no code to run it.
            #[cfg(feature = "purge")]
            () if session_cli::is_destroy(&command) => {
                // The destroy is the daemon's (owner, 2026-11-12): this process
                // opens no store for it.
                let wiring = Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
                let client = crate::daemon::client(&wiring, &self.version);
                // The hold is this process's (s4-Q14, H4; H-Q5 revised): the
                // destroy's warning and discard read this home's.
                let holds = reclaim_application::Holds(fact_spool::Spool::at_home(
                    wiring.fs(),
                    wiring.home(),
                ));
                // At her terminal the removal's confirmation is asked there
                // (step 10c U11).
                let asking = crate::interview::StdTerminal::new(&self.env);
                destroy(&command, &client, (&holds, &asking), speaker, (out, err))
            }
            () => unreachable!(
                "every session verb is the daemon's: is_read, is_asks, is_child, is_destroy"
            ),
        };
        said(ran)
    }

    /// Whether this process was started by hand: no launch environment (`CTXLOOM_SESSION`
    /// absent or empty), so a hook in it does nothing (R-hand-started-paused).
    pub(crate) fn hand_started(&self) -> bool {
        self.env
            .utf8(run_ports::SESSION_VARIABLE)
            .is_none_or(str::is_empty)
    }

    /// `hook ...`: an engine's callback. Stdout is the engine's input and
    /// only that; what a hook can foresee going wrong it warns of on the
    /// diagnostic channel and still succeeds. `input` is its payload.
    pub fn hook(
        &mut self,
        input: &str,
        call: &Call<'_>,
        speaker: &Speaker<'_>,
        out: &mut dyn Write,
        err: &mut dyn Write,
    ) -> Result<Exit, Failure> {
        // A session ctxloom did not launch (the human typed the engine's command in a
        // project whose settings carry ctxloom's hooks) has no launch environment, and its
        // hooks do nothing, on every event: no output, no daemon started, no project id
        // minted, nothing recorded, no prompt blocked (R-hand-started-paused). Decided once,
        // here, before anything is read, built or started.
        if self.hand_started() {
            return Ok(Exit::OK);
        }
        // The hook's bound (S16) runs from its start.
        let started = std::time::Instant::now();
        let hook = hook_cli::Hook::from_arg_matches(matches_of(call, "hook"))
            .unwrap_or_else(|e| unreachable!("clap parsed it: {e}"));
        // The session the hooks run in, by its resource name (s3-Q3).
        let harp = crate::capture::harp_of(self.env.utf8(run_ports::SESSION_VARIABLE));
        let hook_cli::HookVerb::Execute { hook_name } = &hook.verb;
        let outcome = if hook_name == hook_cli::STATUSLINE {
            // Rendering only, with the project's waiting asks counted by a
            // daemon already serving (never started for it, and 0 when it
            // cannot answer in time), and the records its session's outbox
            // holds counted from the spool on disk (a home and a file
            // system, read-only; owner ruling 2026-12-04), so the count is
            // there when no daemon is. No application is built.
            Ok(hook_cli::statusline(
                input,
                &harp,
                crate::hook_asks::waiting(&self.env),
                held_in_outbox(&self.env),
            ))
        } else if hook_name == hook_cli::ASKS {
            // The same count, from the same reader, for an engine's own UI
            // to poll (opencode's TUI plugin): nothing recorded, no daemon
            // started.
            Ok(hook_cli::asks(crate::hook_asks::waiting(&self.env)))
        } else {
            // A hook is a process of its own. One whose environment names an
            // endpoint (M10b's container arrival, OD-13) delivers there alone,
            // never spawning a daemon and never holding. Any other delivers to
            // the user's daemon, rediscovered at each hook (B1, D27) and
            // started if none serves, within its bound (S16), or holds its
            // facts in its session's hold (s4-Q14, H2).
            let endpoint = self
                .env
                .utf8(run_ports::ENDPOINT_VARIABLE)
                .filter(|e| !e.is_empty());
            // The run names its session, by id, in the engine's environment.
            let ids = RunIds::from_environment(
                self.env.utf8(run_ports::SESSION_VARIABLE),
                self.env.utf8(run_ports::INCARNATION_VARIABLE),
            );
            let recording: Box<dyn hook_relay::Recording> = match endpoint {
                Some(endpoint) => Box::new(HookRecording::new(
                    HookSink::from_environment(
                        Some(endpoint),
                        self.env.utf8(run_ports::BEARER_VARIABLE),
                        self.env.utf8(run_ports::TLS_CERT_VARIABLE),
                        ctxloom_compose::daemon::own_offer(&self.env),
                    ),
                    ids,
                )),
                None => {
                    let wiring =
                        Wiring::new(Arc::clone(&self.env)).map_err(|e| failed(Box::new(e)))?;
                    Box::new(HoldingRecording::new(
                        DaemonReach(Arc::clone(&self.env)),
                        fact_spool::Spool::at_home(wiring.fs(), wiring.home()),
                        ids,
                        crate::daemon::own_stamp(&self.env, &self.version),
                        self.env
                            .utf8(run_ports::SESSION_VARIABLE)
                            .unwrap_or_default(),
                        ctxloom_compose::daemon::own_offer(&self.env),
                        started,
                    ))
                }
            };
            let setup = self.hooks().map_err(|e| failed(Box::new(e)))?;
            hook_cli::execute_recording(&hook.engine, hook_name, input, &harp, &setup, &*recording)
        }
        .map_err(declined)?;
        for warning in &outcome.warnings {
            speaker.notice(warning, err);
        }
        // Print and FLUSH (`hook_cli::deliver`). Nothing is acknowledged
        // afterwards: the messages the context carries were recorded
        // delivered by the daemon before it handed them (owner 2026-12-10).
        hook_cli::deliver(&outcome, out).map_err(|e| {
            Failure::new(
                CliError::Output {
                    detail: e.to_string(),
                },
                Exit::FAILED,
            )
        })?;
        Ok(Exit::OK)
    }
}

/// What a `session` or `trust` command came to: its exit (a preview that
/// would change something, 17 under `--detailed-exitcode`), or why it failed,
/// with the refusals it holds.
fn said(ran: Result<session_cli::Done, session_cli::Failure>) -> Result<Exit, Failure> {
    match ran {
        Ok(done) => Ok(if done.would_change {
            Exit::WOULD_CHANGE
        } else {
            Exit::OK
        }),
        Err(failure) => Err(failure.failure),
    }
}

/// `session remove|sweep` on the daemon's client: a `purge`
/// build's alone.
#[cfg(feature = "purge")]
fn destroy<R: daemon_api_client::SessionRemovals>(
    command: &session_cli::Session,
    client: &R,
    (holds, asking): (
        &dyn reclaim_application::SessionHolds,
        &dyn session_cli::Asking,
    ),
    speaker: &Speaker<'_>,
    streams: (&mut dyn Write, &mut dyn Write),
) -> Result<session_cli::Done, session_cli::Failure> {
    session_cli::destroy(command, client, holds, asking, speaker, streams)
}

#[cfg(test)]
#[path = "sessions.test.rs"]
mod tests;
