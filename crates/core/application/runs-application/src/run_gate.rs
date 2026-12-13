//! The gate over every runner (design 3.6, 8.1, 8.2). The bearer
//! `r.<run>.<token>` names a run; the gate admits the run's recorded ATTACH key,
//! compared in constant time. The user bearer, another run's key, a
//! bootstrap token, a malformed one are a bare UNAUTHENTICATED that says
//! nothing of why (S11). The bootstrap token buys one thing, the
//! [`RunGate::exchange`] for the attach key.
//!
//! What a run may send is a CLOSED list, deny by default
//! ([`run_allowlist`]): the coordinator commands a session uses to run its
//! own children and its own deliveries. No fact, no wake, no keep-alive, no
//! command only the user sends. The RPCs a run may call are `daemon-api`'s
//! `RunScoped` table.
//!
//! Evidence is the daemon's, never the caller's (8.2). [`RunGate::stamp`]
//! overwrites the requester of every guarded command with the run's own
//! session, addresses a delivery at the run's own session, and, on a
//! `LaunchChild`, replaces everything evidential: the child's project, root
//! and session, its trust and the delegation limit. What the launch IS
//! (harp, engine, agent, environment, program) rides the child's own
//! `AgentLaunched`, which the daemon recorded at the hand-off. A launch the daemon can
//! derive nothing for carries the EMPTY target and is refused by the
//! aggregate (`sessions-child-target-missing`).

use std::sync::Arc;

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, Scheme, Unauthenticated,
};
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover};
use angzarr_embedded::Payload;
use library_tree::LibraryCommand;
use run_ports::{Bearer, HolderKind, Token, TokenDigest, TokenSource};
use sessions::{DeliverMessages, LaunchChild, SessionCommand, TargetTrust};

use crate::footprint::Denied;
use crate::gate::url;
use crate::identity::Identity;
use crate::stamp::stamped;

/// What a run's gate knows of its run, fixed when its listener opens.
#[derive(Clone, Debug, PartialEq)]
pub struct RunFacts {
    /// The run and the session it speaks for.
    pub identity: Identity,
    /// The project whose store the listener serves.
    pub project_id: String,
}

/// What the daemon derives for one child launch from its registry, its
/// trust index and its own plan of the child (the one function
/// `CreateHandOff` plans and seals with).
#[derive(Clone, Debug, PartialEq)]
pub struct ChildEvidence {
    pub project_id: String,
    pub root: String,
    /// The child's stable session id, derived from its project and harp.
    pub session: String,
    pub trust: TargetTrust,
    /// Where the child's readable outputs go: its project's config's output
    /// root, then its harp. The child's mint is made from it, so the client
    /// never says it.
    pub output_dir: String,
}

/// The daemon's records a launch's evidence is read from. Synchronous: a
/// gate's stamp returns no error and holds no lock.
pub trait ChildPlans: Send + Sync {
    /// The evidence for the launch `asked`, or none: the project it names is
    /// not registered, or its plan failed.
    fn plan(&self, run: &RunFacts, asked: &LaunchChild) -> Option<ChildEvidence>;

    /// Where the session the run speaks for is, as its record says: what a
    /// child of its own project is placed beside. None: not recorded, and a
    /// same-project child is then placed nowhere (the launch is refused).
    /// Required, so an impl decides.
    fn owner_place(&self, run: &RunFacts) -> Option<crate::OwnerPlace>;
}

/// The commands a run may send: deny by default. Each is one of the
/// session domain's, stamped by [`RunGate::stamp`].
pub fn run_allowlist() -> Allowlist {
    [
        url::<sessions::LaunchChild>(),
        url::<sessions::ClearChild>(),
        url::<sessions::SendMessage>(),
        url::<sessions::SetSessionTitle>(),
        url::<sessions::RequestRetitle>(),
        url::<sessions::DeliverMessages>(),
        // A run's ask for more than its footprint.
        url::<runs::RequestGrant>(),
    ]
    .into_iter()
    .chain(run_library_commands())
    .fold(Allowlist::none(), |list, url| {
        list.send(BodyKind::Command, url)
    })
}

/// The library commands a run may send, judged against its footprint by the
/// stamp: its writes. The one list a station acting for a run is allowed too.
///
/// A run is allowed NONE of the four messages that bind it to an intent:
/// `RecordStepDone`, `RecordStepFailed`, `RecordTreeObserved` (facts) and
/// `AbandonIntent` (a command). The step-fact and abandon halves of the binding
/// machinery are built and tested but off, since nothing lists those messages:
/// `fact_denial` holds a step done's observed paths to the grant's, the abandon's
/// `writer` is stamped from the run, and the library aggregate refuses an abandon
/// that names no writer.
///
/// The command-id half is LIVE. `namespaced` derives every allowed library
/// command's `command_id` (the intent's request id) through `run_request_id`, for
/// a run and for a station acting for one, so a runner-side writer must expect its
/// intents under derived ids, and look them up by the same derivation. It is
/// deterministic, so a resend is still a duplicate, and a run sending another
/// run's command id gets an intent of its own.
///
/// A deliberate widening lists the facts on a run's record and the abandon here,
/// after the two gaps are closed: (5) the aggregate still refuses a run abandoning
/// its own intent when the intent's evidence writer is the run's, and cannot tell
/// a run's decision from the daemon's, so it needs a typed own-marker on the
/// abandon; (6i) the aggregate does not check a step fact's observed paths against
/// the intent's own step paths, so a run could restate ids inside its grant that
/// its step did not write, which matters where two runs' grants overlap.
pub(crate) fn run_library_commands() -> Vec<String> {
    vec![
        url::<library_tree::ReplaceFile>(),
        url::<library_tree::CreateDirectory>(),
        url::<library_tree::TrashPath>(),
        url::<library_tree::MovePath>(),
        url::<library_tree::RunSequence>(),
    ]
}
/// What the daemon's records hold of one run: whom it speaks for, the grant
/// it was launched with, and the digests of its two credentials. Never a
/// credential's value.
#[derive(Clone, Debug, PartialEq)]
pub struct RunRecord {
    pub facts: RunFacts,
    /// The delegation limit the run's launch recorded: what a `LaunchChild`
    /// of this run is stamped with, whatever its payload says.
    pub delegation_limit: u32,
    /// The type URLs of the facts this run's runner may write, on top of
    /// [`run_allowlist`]'s commands (design 3.6, 5): built per session from
    /// its recorded permission set.
    pub fact_urls: Vec<String>,
    /// The bootstrap token's digest, minted at launch. Void once an attach
    /// key has been issued.
    pub bootstrap: TokenDigest,
    /// The attach key's digest, once the exchange has issued one.
    pub attach: Option<TokenDigest>,
    /// What the run's runner may do to the library trees: the footprint its
    /// enqueue recorded, with every grant an answered ask added. None for a
    /// run enqueued without one: it may write no library tree.
    pub footprint: Option<runs::Footprint>,
}

/// Whether an attach key's digest was recorded by this call or an earlier one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issued {
    Recorded,
    /// A key was issued before: the bootstrap token is spent.
    Already,
}

/// The records a gate reads and the one it writes: the run's stream. A gate
/// keeps no state of its own, so one built after a daemon restart admits
/// what the earlier one did.
pub trait RunRecords: Send + Sync {
    /// The record of the run `run` (its UUID text); none when the daemon
    /// holds no run of that name.
    fn record<'a>(&'a self, run: &'a str) -> BoxFuture<'a, Option<RunRecord>>;

    /// Record `digest` as the attach key of `run`, once: keyed by the run, so
    /// a second issue is [`Issued::Already`] and changes nothing.
    fn issue<'a>(&'a self, run: &'a str, digest: TokenDigest) -> BoxFuture<'a, Issued>;
}

/// Who a runner's attach key admits: the run's address and what the daemon
/// stamps onto its commands.
#[derive(Clone, Debug, PartialEq)]
pub struct Runner {
    facts: RunFacts,
    delegation_limit: u32,
    footprint: Option<runs::Footprint>,
}

impl Runner {
    /// A runner of `facts`, with the evidence its commands are stamped with.
    pub(crate) fn of(
        facts: RunFacts,
        delegation_limit: u32,
        footprint: Option<runs::Footprint>,
    ) -> Runner {
        Runner {
            facts,
            delegation_limit,
            footprint,
        }
    }

    /// What the run's footprint names, if it has one.
    pub fn footprint(&self) -> Option<&runs::Footprint> {
        self.footprint.as_ref()
    }

    /// The run's address.
    pub fn identity(&self) -> &Identity {
        &self.facts.identity
    }

    /// The run's id as UUID text: what the records and the bearer name it by.
    pub fn run_id(&self) -> String {
        uuid_text(&self.facts.identity.run.value)
    }

    /// The session's stable id as UUID text.
    pub fn session_id(&self) -> String {
        uuid_text(&self.facts.identity.session.value)
    }

    /// The session the runner speaks for, by resource name
    /// (`projects/{project}/sessions/{harp}`): what the daemon API takes a
    /// requester or an owner from.
    pub fn session_resource(&self) -> String {
        format!(
            "projects/{}/sessions/{}",
            self.facts.project_id, self.facts.identity.harp
        )
    }
}

/// The gate over ALL runners (design 3.6): `identify` finds the run the
/// bearer names in the records and admits the attach key recorded for it.
#[derive(Clone)]
pub struct RunGate {
    records: Arc<dyn RunRecords>,
    plans: Arc<dyn ChildPlans>,
    tokens: Arc<dyn TokenSource>,
}

impl std::fmt::Debug for RunGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunGate").finish_non_exhaustive()
    }
}

impl RunGate {
    pub fn new(
        records: Arc<dyn RunRecords>,
        plans: Arc<dyn ChildPlans>,
        tokens: Arc<dyn TokenSource>,
    ) -> RunGate {
        RunGate {
            records,
            plans,
            tokens,
        }
    }

    /// The run's record and the token a bearer credential presents, when it
    /// names a run the records hold.
    async fn presented(&self, credential: &Credential) -> Option<(String, Token, RunRecord)> {
        if credential.scheme() != Scheme::Bearer {
            return None;
        }
        let text = std::str::from_utf8(credential.expose_secret()).ok()?;
        let (holder, token) = Bearer::parse(text).ok()?;
        if holder.kind != HolderKind::Run {
            return None;
        }
        let record = self.records.record(&holder.root).await?;
        Some((holder.root, token, record))
    }

    /// The runner `credential` is the not yet exchanged bootstrap bearer of,
    /// without spending it: what a stream checks before it reads on, and
    /// [`RunGate::exchange`] then spends.
    pub async fn bootstrap(&self, credential: &Credential) -> Result<Runner, Unauthenticated> {
        let (_, token, record) = self.presented(credential).await.ok_or(Unauthenticated)?;
        if record.attach.is_some() || !record.bootstrap.matches(&token) {
            return Err(Unauthenticated);
        }
        Ok(Runner {
            facts: record.facts,
            delegation_limit: record.delegation_limit,
            footprint: record.footprint,
        })
    }

    /// The bootstrap exchange: `credential` is a run's bootstrap bearer, not
    /// yet exchanged; the answer is the attach bearer, shown to the runner
    /// once and kept by it in memory alone. The bootstrap token is void from
    /// then on, across daemon restarts: it is the record that says so.
    pub async fn exchange(&self, credential: &Credential) -> Result<Bearer, Unauthenticated> {
        let (run, token, record) = self.presented(credential).await.ok_or(Unauthenticated)?;
        if record.attach.is_some() || !record.bootstrap.matches(&token) {
            return Err(Unauthenticated);
        }
        let key = self.tokens.mint();
        match self.records.issue(&run, key.digest()).await {
            Issued::Recorded => Ok(Bearer::compose(&run, &key)),
            Issued::Already => Err(Unauthenticated),
        }
    }

    /// Whether `cover` is the library stream of a tree the run's footprint
    /// names. A stamp that refused a command leaves its cover no root, which
    /// names none.
    fn footprint_tree(&self, runner: &Runner, cover: &Cover) -> bool {
        cover.domain == library_tree::LIBRARY_DOMAIN
            && cover.root.as_ref().is_some_and(|root| {
                runner
                    .footprint
                    .iter()
                    .flat_map(|f| &f.trees)
                    .any(|grant| library_tree::tree_root(&grant.tree).value == root.value)
            })
    }

    /// Why `runner` may not send the library command `book` carries, or none:
    /// the book is no library command, or the footprint allows it. The stamp
    /// leaves a refused command no stream; this says why, by a stable code
    /// ([`Denied`]).
    pub fn denial(&self, runner: &Runner, book: &CommandBook) -> Option<Denied> {
        let command = match book.page.as_ref().and_then(|page| page.body.as_ref()) {
            Some(command_page::Body::Command(command)) => command,
            Some(command_page::Body::Fact(_)) => return self.fact_denial(runner, book),
            None => return None,
        };
        let library = LibraryCommand::from_any(command.payload.as_ref()?).ok()?;
        let Some(tree) = crate::footprint::tree_of(&library) else {
            return Some(Denied::NotARunsCommand);
        };
        let addressed = book
            .cover
            .as_ref()
            .and_then(|cover| cover.root.as_ref())
            .is_some_and(|root| root.value == library_tree::tree_root(tree).value);
        if !addressed {
            return Some(Denied::WrongStream {
                tree: tree.to_string(),
            });
        }
        crate::footprint::judge(runner.footprint.as_ref(), &library).err()
    }

    /// Why `runner` may not record the library fact `book` carries, or none:
    /// a library fact is the record of a step the runner made on a tree's
    /// files, so it needs a WRITE grant on the tree whose stream it is for. A
    /// tree the footprint only reads, or does not name, is refused as no
    /// grant, which a runner answers by asking.
    fn fact_denial(&self, runner: &Runner, book: &CommandBook) -> Option<Denied> {
        let cover = book.cover.as_ref()?;
        if cover.domain != library_tree::LIBRARY_DOMAIN {
            return None;
        }
        let root = cover.root.as_ref()?;
        let writes: Vec<&runs::TreeGrant> = runner
            .footprint
            .iter()
            .flat_map(|f| &f.trees)
            .filter(|grant| {
                grant.access == runs::GrantAccess::Write
                    && library_tree::tree_root(&grant.tree).value == root.value
            })
            .collect();
        if writes.is_empty() {
            return Some(Denied::NoGrant {
                tree: uuid_text(&root.value),
            });
        }
        // A step done restates what the step left: only paths a write grant
        // of the tree covers.
        let Some(command_page::Body::Fact(fact)) =
            book.page.as_ref().and_then(|page| page.body.as_ref())
        else {
            return None;
        };
        let payload = fact.payload.as_ref()?;
        crate::footprint::observed_denial(&writes, payload)
    }

    /// `asked` with its evidence replaced by what the daemon derives.
    fn evidenced(&self, runner: &Runner, asked: LaunchChild) -> LaunchChild {
        let derived = self.plans.plan(&runner.facts, &asked);
        let owner = self.plans.owner_place(&runner.facts);
        let (project_id, root, session, trust, output_dir) = match derived {
            Some(found) => (
                found.project_id,
                found.root,
                found.session,
                found.trust,
                found.output_dir,
            ),
            None => Default::default(),
        };
        // A child of the owner's own project sits beside it, with no config
        // read; one launched into another keeps its target project's.
        let output_dir = match crate::output_source(owner.as_ref(), &project_id, &asked.harp) {
            crate::OutputSource::Owner(Ok(Some(beside))) => beside,
            crate::OutputSource::Owner(_) => String::new(),
            crate::OutputSource::TargetConfig => output_dir,
        };
        LaunchChild {
            child_project_id: project_id,
            child_root: root,
            child_session: session,
            trust,
            delegation_limit: runner.delegation_limit,
            output_dir,
            ..asked
        }
    }
}

impl Gate for RunGate {
    type Identity = Runner;

    fn identify<'a>(
        &'a self,
        arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<Runner>, Unauthenticated>> {
        let _ = arrival;
        Box::pin(async move {
            let (_, token, record) = self
                .presented(credential.ok_or(Unauthenticated)?)
                .await
                .ok_or(Unauthenticated)?;
            if !record
                .attach
                .as_ref()
                .is_some_and(|key| key.matches(&token))
            {
                return Err(Unauthenticated);
            }
            let allowlist = record
                .fact_urls
                .iter()
                .fold(run_allowlist(), |list, url| list.send(BodyKind::Fact, url));
            let runner = Runner {
                facts: record.facts,
                delegation_limit: record.delegation_limit,
                footprint: record.footprint,
            };
            Ok(Principal::new(runner, allowlist))
        })
    }

    /// The run's own streams, and any session stream: whether a child's
    /// stream is the run's to address is the session aggregate's owner rule
    /// over the stamped requester, which the cover alone cannot say. A fact
    /// is the runner's own: [`RunGate::stamp`] leaves one meant for another
    /// session's stream with no stream, which this refuses.
    fn owns(&self, runner: &Runner, cover: &Cover) -> bool {
        let identity = runner.identity();
        *cover == identity.run_cover()
            || *cover == identity.session_cover()
            || (cover.domain == sessions::SESSION_DOMAIN && cover.root.is_some())
            || self.footprint_tree(runner, cover)
    }

    fn stamp(&self, runner: &Runner, mut book: CommandBook) -> CommandBook {
        let refused = self.denial(runner, &book).is_some();
        if !refused {
            namespaced(runner, &mut book);
        }
        let identity = runner.identity();
        let Some(page) = book.page.as_mut() else {
            return book;
        };
        let command = match page.body.as_mut() {
            Some(command_page::Body::Command(command)) => command,
            Some(command_page::Body::Fact(_)) => {
                book.cover = refused_if_foreign(identity, book.cover.take());
                // A library fact the footprint does not allow is left no
                // stream, which the re-check after the stamp refuses.
                if refused {
                    book.cover = book.cover.take().map(|cover| Cover {
                        root: None,
                        ..cover
                    });
                }
                return book;
            }
            None => return book,
        };
        let is_library = command
            .payload
            .as_ref()
            .is_some_and(|payload| LibraryCommand::from_any(payload).is_ok());
        if is_library {
            // A library command is judged against the footprint (`denial`): one
            // refused is left no stream, which the re-check after the stamp
            // refuses.
            if refused {
                book.cover = book.cover.take().map(|cover| Cover {
                    root: None,
                    ..cover
                });
            }
            return book;
        }
        let Some(Ok(decoded)) = command.payload.as_ref().map(SessionCommand::from_any) else {
            return book;
        };
        let requester = identity.requester(&runner.facts.project_id);
        let stamped = match stamped(decoded, &requester) {
            SessionCommand::LaunchChild(asked) => self.evidenced(runner, asked).into(),
            other => other,
        };
        if matches!(
            stamped,
            SessionCommand::DeliverMessages(DeliverMessages { .. })
        ) {
            book.cover = Some(identity.session_cover());
        }
        command.payload = Some(stamped.to_any());
        book
    }
}

/// The request id of the intent a run's id `given` names: derived from the run
/// and the id, so each run's intents are its own and a run naming another's
/// id names an intent of its own that is not there. The gate sends every id a
/// run names a library intent by through this: a command's own id (the
/// intent's request id), a step fact's `request_id`, an abandon's.
pub fn run_request_id(run: &str, given: &str) -> String {
    uuid::Uuid::new_v5(
        &uuid::Uuid::NAMESPACE_URL,
        format!("ctxloom:run:{run}:intent:{given}").as_bytes(),
    )
    .hyphenated()
    .to_string()
}

/// The writer a run's decisions are stamped with: the run, never the
/// sender's word.
pub(crate) fn run_writer(run: &str) -> String {
    format!("run:{run}")
}

/// A run's library intents put into the run's own namespace: its command
/// ids, the request ids of its step facts, and an abandon's (which also names
/// the run as the writer that decides, whatever it sent).
fn namespaced(runner: &Runner, book: &mut CommandBook) {
    let run = runner.run_id();
    let Some(CommandPage {
        command_id, body, ..
    }) = book.page.as_mut()
    else {
        return;
    };
    match body {
        Some(command_page::Body::Command(command)) => {
            let Some(Ok(library)) = command.payload.as_ref().map(LibraryCommand::from_any) else {
                return;
            };
            if let Some(id) = command_id.as_mut() {
                let given = uuid_text(&id.value);
                let mapped = uuid::Uuid::parse_str(&run_request_id(&run, &given))
                    .expect("a derived id is a UUID");
                id.value = mapped.as_bytes().to_vec().into();
            }
            if let LibraryCommand::AbandonIntent(mut abandon) = library {
                abandon.request_id = run_request_id(&run, &abandon.request_id);
                abandon.writer = run_writer(&run);
                command.payload = Some(LibraryCommand::AbandonIntent(abandon).to_any());
            }
        }
        Some(command_page::Body::Fact(fact)) => {
            let Some(payload) = fact.payload.as_mut() else {
                return;
            };
            if let Some(mapped) = step_fact_in_namespace(&run, payload) {
                *payload = mapped;
            }
        }
        None => {}
    }
}

/// `payload` as a step fact (done or failed) whose request id is in `run`'s
/// namespace; none for any other message.
fn step_fact_in_namespace(
    run: &str,
    payload: &angzarr_embedded::Any,
) -> Option<angzarr_embedded::Any> {
    use angzarr_embedded::markup::DomainMessage;
    type DoneWire = <library_tree::RecordStepDone as DomainMessage>::Wire;
    type FailedWire = <library_tree::RecordStepFailed as DomainMessage>::Wire;
    if payload.type_url == crate::gate::url::<library_tree::RecordStepDone>() {
        let mut wire = prost::Message::decode(payload.value.as_ref())
            .ok()
            .map(|w: DoneWire| w)?;
        wire.request_id = run_request_id(run, &wire.request_id);
        return angzarr_embedded::Any::from_msg(&wire).ok();
    }
    if payload.type_url == crate::gate::url::<library_tree::RecordStepFailed>() {
        let mut wire = prost::Message::decode(payload.value.as_ref())
            .ok()
            .map(|w: FailedWire| w)?;
        wire.request_id = run_request_id(run, &wire.request_id);
        return angzarr_embedded::Any::from_msg(&wire).ok();
    }
    None
}

fn uuid_text(bytes: &[u8]) -> String {
    uuid::Uuid::from_slice(bytes)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default()
}

/// A fact's cover as sent, unless it names a session stream that is not the
/// runner's own: that one is a forged or buggy send, and its cover is made
/// one no runner owns (the same domain, no stream), so the re-check after the
/// stamp refuses it. A fact for the runner's own streams, or for a domain the
/// runner has no stream in (the allowlist and reach refuse that), is
/// unchanged.
fn refused_if_foreign(identity: &Identity, cover: Option<Cover>) -> Option<Cover> {
    match cover {
        Some(sent)
            if sent.domain == sessions::SESSION_DOMAIN && sent != identity.session_cover() =>
        {
            Some(Cover { root: None, ..sent })
        }
        other => other,
    }
}

#[cfg(test)]
#[path = "run_gate.test.rs"]
mod tests;

#[cfg(test)]
#[path = "run_gate_footprint.test.rs"]
mod footprint_tests;

#[cfg(test)]
#[path = "run_gate_facts.test.rs"]
mod fact_tests;
