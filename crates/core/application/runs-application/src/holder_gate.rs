//! The gate over every holder (design 7.2): the bearer `<kind>.<root>.<token>`
//! names a RUN (`r`) or a SITE's station (`s`), and one gate admits the
//! recorded attach key of either. A run is exactly what [`RunGate`] admits,
//! unchanged; a site has an allowlist of its own ([`site_allowlist`]), is
//! fenced by its attach key, and reaches a run only by ACTING FOR it
//! ([`HolderGate::acting_for`]), where the run's own footprint check judges
//! every message: a station's authority over a run is that run's footprint,
//! never the union.
//!
//! Commands are a closed list per kind; a holder's record can add FACTS to
//! its list and never a command, so the command that attaches a station
//! ([`station_attach_url()`], the daemon's) is on no holder's list.

use std::sync::Arc;

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Gate, Principal, Scheme, Unauthenticated,
};
use angzarr_embedded::v1::{CommandBook, Cover, ReferenceBook};
use angzarr_embedded::Payload;
use run_ports::{Bearer, HolderId, HolderKind, Token, TokenDigest, TokenSource};

use crate::footprint::Denied;
use crate::gate::url;
use crate::run_gate::{ChildPlans, Issued, RunFacts, RunGate, RunRecord, RunRecords, Runner};
use crate::user_gate::user_entries;

/// The type URL of the command that attaches a station to its site. Only the daemon sends it, on
/// the bootstrap exchange: it is on no run's list and no site's, and a record cannot add a
/// command.
pub fn station_attach_url() -> String {
    url::<station::AttachStation>()
}

/// What kind of site a station serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    Host,
    Container,
    Remote,
}

/// The site whose station fronts a run: the station that may act for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fronting {
    pub site: String,
}

/// What the daemon holds of a run holder.
#[derive(Clone, Debug, PartialEq)]
pub struct RunPrincipal {
    pub facts: RunFacts,
    pub delegation_limit: u32,
    pub footprint: Option<runs::Footprint>,
    /// The site station that fronts the run; none for a run no station
    /// fronts.
    pub fronted_by: Option<Fronting>,
    /// Whether the run has not ended.
    pub live: bool,
}

/// What the daemon holds of a site holder.
#[derive(Clone, Debug, PartialEq)]
pub struct SitePrincipal {
    pub site: String,
    pub kind: SiteKind,
    /// The library trees of the site the station may write facts on.
    pub trees: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HolderPrincipal {
    Run(RunPrincipal),
    Site(SitePrincipal),
}

/// One holder's record: whom it is, the facts it may add to its kind's list,
/// and the digests of its two credentials. A site's attach key is revoked
/// when its station is released or replaced, so a record that holds a key
/// holds the current station's.
#[derive(Clone, Debug, PartialEq)]
pub struct HolderRecord {
    pub principal: HolderPrincipal,
    pub urls: Vec<String>,
    pub bootstrap: TokenDigest,
    pub attach: Option<TokenDigest>,
}

/// The records a holder gate reads and the one it writes. Keeps no state of
/// the gate's own, as [`RunRecords`] does not.
pub trait HolderRecords: Send + Sync {
    fn record<'a>(&'a self, holder: &'a HolderId) -> BoxFuture<'a, Option<HolderRecord>>;

    /// Record `digest` as the attach key of `holder`, once.
    fn issue<'a>(&'a self, holder: &'a HolderId, digest: TokenDigest) -> BoxFuture<'a, Issued>;
}

/// A site's station, as the gate admits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub site: String,
    pub kind: SiteKind,
    /// The digest of the attach key it was admitted by (none before it attached): the station
    /// is current only while the record holds this key.
    attach: Option<Vec<u8>>,
    trees: Vec<String>,
}

/// Who a holder's attach key admits.
#[derive(Clone, Debug, PartialEq)]
pub enum Holder {
    Run(Runner),
    Site(Station),
    /// A station acting for a run it fronts: the run's own view, held by the
    /// station and the key it was admitted by, so a stream open for it is
    /// fenced when the station is.
    Acting {
        runner: Runner,
        by: Station,
    },
}

/// Why a station may not act for a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActingRefused {
    /// The station's attach key is no longer its site's: it was released or replaced.
    Fenced,
    /// The daemon holds no such run.
    NoSuchRun,
    /// The run has ended.
    NotLive,
    /// Another site or no station fronts the run.
    NotYours,
}

/// A site's commands and facts, closed: the enqueue of a run, the
/// observation and capture facts of its trees and runs, a hooks run's start,
/// and `extra` facts its record names. No command a run's list holds, and
/// none only the human sends.
pub fn site_allowlist(extra: &[String]) -> Allowlist {
    let library = <library_tree::LibraryFact as angzarr_embedded::Payload>::type_urls();
    let facts = library
        .into_iter()
        .chain(crate::capture_fact_urls())
        .chain([url::<runs::RecordRunnerStarted>()])
        .chain(extra.iter().cloned());
    facts
        .fold(Allowlist::none(), |list, fact| {
            list.send(BodyKind::Fact, fact)
        })
        .send(BodyKind::Command, url::<runs::EnqueueRun>())
}

/// The request metadata that names the run a station acts for.
pub const ACTING_FOR_METADATA: &str = "ctxloom-acting-for";

/// What a station acting for a run may send: the library's commands the run's
/// footprint judges, and nothing else a run's list holds.
fn acting_allowlist() -> Allowlist {
    crate::run_gate::run_library_commands()
        .into_iter()
        .fold(Allowlist::none(), |list, command| {
            list.send(BodyKind::Command, command)
        })
}

/// The user's list as it is cut once stations send the library's work
/// (applied by the daemon's gate when stations land): today's list without
/// the library's commands and the step facts, and with `station_commands`,
/// the commands only the human sends (taking a site over). The library's
/// observation facts stay.
pub fn user_allowlist_recut(station_commands: &[String]) -> Allowlist {
    let library = <library_tree::LibraryCommand as angzarr_embedded::Payload>::type_urls();
    let steps = [
        url::<library_tree::RecordStepDone>(),
        url::<library_tree::RecordStepFailed>(),
    ];
    user_entries()
        .into_iter()
        .filter(|(kind, url)| match kind {
            BodyKind::Command => !library.contains(url),
            BodyKind::Fact => !steps.contains(url),
        })
        .chain(
            station_commands
                .iter()
                .map(|url| (BodyKind::Command, url.clone())),
        )
        .fold(Allowlist::none(), |list, (kind, url)| list.send(kind, url))
}

/// The run view of the holder records: what [`RunGate`] reads.
struct RunsOfHolders(Arc<dyn HolderRecords>);

impl RunRecords for RunsOfHolders {
    fn record<'a>(&'a self, run: &'a str) -> BoxFuture<'a, Option<RunRecord>> {
        Box::pin(async move {
            let record = self.0.record(&HolderId::run(run)).await?;
            let HolderPrincipal::Run(principal) = record.principal else {
                return None;
            };
            Some(RunRecord {
                facts: principal.facts,
                delegation_limit: principal.delegation_limit,
                fact_urls: record.urls,
                bootstrap: record.bootstrap,
                attach: record.attach,
                footprint: principal.footprint,
            })
        })
    }

    fn issue<'a>(&'a self, run: &'a str, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move { self.0.issue(&HolderId::run(run), digest).await })
    }
}

/// The holder records of a store that holds runs alone: every site is
/// absent, and no run is fronted.
struct RunsAsHolders(Arc<dyn RunRecords>);

impl HolderRecords for RunsAsHolders {
    fn record<'a>(&'a self, holder: &'a HolderId) -> BoxFuture<'a, Option<HolderRecord>> {
        Box::pin(async move {
            if holder.kind != HolderKind::Run {
                return None;
            }
            let record = self.0.record(&holder.root).await?;
            Some(HolderRecord {
                principal: HolderPrincipal::Run(RunPrincipal {
                    facts: record.facts,
                    delegation_limit: record.delegation_limit,
                    footprint: record.footprint,
                    fronted_by: None,
                    live: true,
                }),
                urls: record.fact_urls,
                bootstrap: record.bootstrap,
                attach: record.attach,
            })
        })
    }

    fn issue<'a>(&'a self, holder: &'a HolderId, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move {
            match holder.kind {
                HolderKind::Run => self.0.issue(&holder.root, digest).await,
                HolderKind::Site => Issued::Already,
            }
        })
    }
}

/// The gate for ONE request: `run`, when it names one, is the run a station
/// acts for (the request's metadata, never its body), so identifying through
/// it is [`HolderGate::admit`]. Its streams, `owns`, `stamp` and validity are
/// the holder gate's.
#[derive(Clone)]
pub struct ActingFor {
    gate: HolderGate,
    run: Option<String>,
}

impl Gate for ActingFor {
    type Identity = Holder;

    fn identify<'a>(
        &'a self,
        arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<Holder>, Unauthenticated>> {
        Box::pin(async move {
            self.gate
                .admit(arrival, credential, self.run.as_deref())
                .await
        })
    }

    fn owns(&self, holder: &Holder, cover: &Cover) -> bool {
        self.gate.owns(holder, cover)
    }

    fn stamp(&self, holder: &Holder, book: CommandBook) -> CommandBook {
        self.gate.stamp(holder, book)
    }

    fn stamp_fact(&self, holder: &Holder, book: ReferenceBook) -> ReferenceBook {
        self.gate.stamp_fact(holder, book)
    }

    fn still_valid<'a>(&'a self, holder: &'a Holder) -> BoxFuture<'a, bool> {
        self.gate.still_valid(holder)
    }
}

/// The gate over every holder. A run holder is [`RunGate`] over the same
/// records; a site holder is judged here.
#[derive(Clone)]
pub struct HolderGate {
    records: Arc<dyn HolderRecords>,
    runs: RunGate,
    tokens: Arc<dyn TokenSource>,
}

impl std::fmt::Debug for HolderGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HolderGate").finish_non_exhaustive()
    }
}

impl HolderGate {
    pub fn new(
        records: Arc<dyn HolderRecords>,
        plans: Arc<dyn ChildPlans>,
        tokens: Arc<dyn TokenSource>,
    ) -> HolderGate {
        let runs = RunGate::new(
            Arc::new(RunsOfHolders(Arc::clone(&records))),
            plans,
            Arc::clone(&tokens),
        );
        HolderGate {
            records,
            runs,
            tokens,
        }
    }

    /// The holder and token a bearer credential presents, and the record the
    /// daemon holds of that holder.
    async fn presented(&self, credential: &Credential) -> Option<(HolderId, Token, HolderRecord)> {
        if credential.scheme() != Scheme::Bearer {
            return None;
        }
        let text = std::str::from_utf8(credential.expose_secret()).ok()?;
        let (holder, token) = Bearer::parse(text).ok()?;
        let record = self.records.record(&holder).await?;
        let kind_matches = matches!(
            (&holder.kind, &record.principal),
            (HolderKind::Run, HolderPrincipal::Run(_))
                | (HolderKind::Site, HolderPrincipal::Site(_))
        );
        kind_matches.then_some((holder, token, record))
    }

    /// The holder `credential` is the not yet exchanged bootstrap bearer of,
    /// without spending it.
    pub async fn bootstrap(&self, credential: &Credential) -> Result<Holder, Unauthenticated> {
        let (_, token, record) = self.presented(credential).await.ok_or(Unauthenticated)?;
        if record.attach.is_some() || !record.bootstrap.matches(&token) {
            return Err(Unauthenticated);
        }
        Ok(holder_of(&record))
    }

    /// The bootstrap exchange of either kind: the attach bearer, shown once;
    /// the bootstrap is void from then on.
    pub async fn exchange(&self, credential: &Credential) -> Result<Bearer, Unauthenticated> {
        let (holder, token, record) = self.presented(credential).await.ok_or(Unauthenticated)?;
        if record.attach.is_some() || !record.bootstrap.matches(&token) {
            return Err(Unauthenticated);
        }
        let key = self.tokens.mint();
        match self.records.issue(&holder, key.digest()).await {
            Issued::Recorded => Ok(Bearer::compose_for(&holder, &key)),
            Issued::Already => Err(Unauthenticated),
        }
    }

    /// Whether `station` is still its site's current attachment: the record
    /// holds the attach key the station was admitted by.
    async fn current(&self, station: &Station) -> bool {
        let Some(record) = self.records.record(&HolderId::site(&station.site)).await else {
            return false;
        };
        station.attach.is_some() && attach_of(&record) == station.attach
    }

    /// The runner view of the run `run` for `station`, to be judged by the
    /// run's own `owns` and `stamp`: only when the station is current, the
    /// run is live and the run is fronted by this station's site.
    pub async fn acting_for(&self, station: &Station, run: &str) -> Result<Runner, ActingRefused> {
        if !self.current(station).await {
            return Err(ActingRefused::Fenced);
        }
        let Some(record) = self.records.record(&HolderId::run(run)).await else {
            return Err(ActingRefused::NoSuchRun);
        };
        let HolderPrincipal::Run(principal) = record.principal else {
            return Err(ActingRefused::NoSuchRun);
        };
        if !principal.live {
            return Err(ActingRefused::NotLive);
        }
        let ours = principal
            .fronted_by
            .as_ref()
            .is_some_and(|f| f.site == station.site);
        if !ours {
            return Err(ActingRefused::NotYours);
        }
        Ok(Runner::of(
            principal.facts,
            principal.delegation_limit,
            principal.footprint,
        ))
    }

    /// A gate over the run records alone, as the run gate was built: every
    /// site is absent and no run is fronted by a station.
    pub fn over_runs(
        records: Arc<dyn RunRecords>,
        plans: Arc<dyn ChildPlans>,
        tokens: Arc<dyn TokenSource>,
    ) -> HolderGate {
        HolderGate::new(Arc::new(RunsAsHolders(records)), plans, tokens)
    }

    /// The gate for one request that acts for `run` (see [`ActingFor`]).
    pub fn acting(&self, run: Option<String>) -> ActingFor {
        ActingFor {
            gate: self.clone(),
            run,
        }
    }

    /// The run gate over the same records: what the run-facing listeners
    /// are given, so a run is admitted by the very code the holder gate
    /// runs for it.
    pub fn run_gate(&self) -> RunGate {
        self.runs.clone()
    }

    /// The holder `credential` admits, as `identify` says; or, when
    /// `acting_for` names a run (the request field [`ACTING_FOR_METADATA`]
    /// carries, never read from a body), the run's own view if the holder is
    /// a current station that fronts that run ([`HolderGate::acting_for`]),
    /// allowed the library's commands alone. A run asking to act for a run,
    /// or a station not entitled to, is the same bare UNAUTHENTICATED.
    pub async fn admit(
        &self,
        arrival: Arrival,
        credential: Option<&Credential>,
        acting_for: Option<&str>,
    ) -> Result<Principal<Holder>, Unauthenticated> {
        let admitted = self.identify(arrival, credential).await?;
        let Some(run) = acting_for else {
            return Ok(admitted);
        };
        let Holder::Site(station) = admitted.identity() else {
            return Err(Unauthenticated);
        };
        let runner = self
            .acting_for(station, run)
            .await
            .map_err(|_| Unauthenticated)?;
        Ok(Principal::new(
            Holder::Acting {
                runner,
                by: station.clone(),
            },
            acting_allowlist(),
        ))
    }

    /// Why `holder` may not send the library command `book` carries, or
    /// none: the same stable code and args ([`Denied`]) whichever kind
    /// asks. A station reaches a run's trees only as that run's runner view
    /// ([`HolderGate::acting_for`]).
    pub fn refusal(&self, holder: &Holder, book: &CommandBook) -> Option<Denied> {
        match holder {
            Holder::Run(runner) | Holder::Acting { runner, .. } => self.runs.denial(runner, book),
            // A station fails closed: asked as itself, a library command is
            // refused, never answered "no refusal".
            Holder::Site(_) => library_command_of(book).then_some(Denied::ActingRequired),
        }
    }
}

impl HolderGate {
    /// [`HolderGate::refusal`] for a fact: a run's runner may record a library fact only on a
    /// tree it holds a write grant on; a station's fact is no library command, so none.
    pub fn fact_refusal(&self, holder: &Holder, book: &ReferenceBook) -> Option<Denied> {
        match holder {
            Holder::Run(runner) | Holder::Acting { runner, .. } => {
                self.runs.fact_denial(runner, book)
            }
            Holder::Site(_) => None,
        }
    }
}

/// The digest of the attach key `record` holds.
fn attach_of(record: &HolderRecord) -> Option<Vec<u8>> {
    record.attach.as_ref().map(|key| key.as_bytes().to_vec())
}

fn holder_of(record: &HolderRecord) -> Holder {
    match &record.principal {
        HolderPrincipal::Run(run) => Holder::Run(Runner::of(
            run.facts.clone(),
            run.delegation_limit,
            run.footprint.clone(),
        )),
        HolderPrincipal::Site(site) => Holder::Site(Station {
            site: site.site.clone(),
            kind: site.kind,
            attach: attach_of(record),
            trees: site.trees.clone(),
        }),
    }
}

impl Gate for HolderGate {
    type Identity = Holder;

    fn identify<'a>(
        &'a self,
        arrival: Arrival,
        credential: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<Holder>, Unauthenticated>> {
        Box::pin(async move {
            let credential = credential.ok_or(Unauthenticated)?;
            let (holder, token, record) =
                self.presented(credential).await.ok_or(Unauthenticated)?;
            if holder.kind == HolderKind::Run {
                let admitted = self.runs.identify(arrival, Some(credential)).await?;
                return Ok(Principal::new(
                    Holder::Run(admitted.identity().clone()),
                    admitted.allowlist().clone(),
                ));
            }
            if !matches!(record.principal, HolderPrincipal::Site(_)) {
                return Err(Unauthenticated);
            }
            let keyed = record
                .attach
                .as_ref()
                .is_some_and(|key| key.matches(&token));
            if !keyed {
                return Err(Unauthenticated);
            }
            Ok(Principal::new(
                holder_of(&record),
                site_allowlist(&record.urls),
            ))
        })
    }

    fn owns(&self, holder: &Holder, cover: &Cover) -> bool {
        match holder {
            Holder::Run(runner) | Holder::Acting { runner, .. } => self.runs.owns(runner, cover),
            Holder::Site(station) => {
                let named = cover.aggregate == station::STATION_DOMAIN
                    && cover.root.as_ref().is_some_and(|root| {
                        root.value == station::station_root(&station.site).value
                    });
                named
                    || (cover.aggregate == library_tree::LIBRARY_DOMAIN
                        && cover.root.as_ref().is_some_and(|root| {
                            station
                                .trees
                                .iter()
                                .any(|tree| library_tree::tree_root(tree).value == root.value)
                        }))
            }
        }
    }

    fn stamp(&self, holder: &Holder, book: CommandBook) -> CommandBook {
        match holder {
            Holder::Run(runner) | Holder::Acting { runner, .. } => self.runs.stamp(runner, book),
            Holder::Site(_) => without_footprint(book),
        }
    }

    fn stamp_fact(&self, holder: &Holder, book: ReferenceBook) -> ReferenceBook {
        match holder {
            Holder::Run(runner) | Holder::Acting { runner, .. } => {
                self.runs.stamp_fact(runner, book)
            }
            Holder::Site(_) => book,
        }
    }

    fn still_valid<'a>(&'a self, holder: &'a Holder) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            match holder {
                Holder::Run(_) => true,
                Holder::Site(station) | Holder::Acting { by: station, .. } => {
                    self.current(station).await
                }
            }
        })
    }
}

/// Whether `book` carries a library command.
fn library_command_of(book: &CommandBook) -> bool {
    book.page
        .as_ref()
        .and_then(|page| page.payload.as_ref())
        .is_some_and(|payload| library_tree::LibraryCommand::from_any(payload).is_ok())
}

/// `book` with the footprint of an enqueue it carries cleared: the footprint
/// of a run is the daemon's to stamp, never a station's.
fn without_footprint(mut book: CommandBook) -> CommandBook {
    let Some(page) = book.page.as_mut() else {
        return book;
    };
    let Some(Ok(runs::RunCommand::EnqueueRun(mut enqueue))) =
        page.payload.as_ref().map(runs::RunCommand::from_any)
    else {
        return book;
    };
    if let Some(grant) = enqueue.grant.as_mut() {
        grant.footprint = None;
    }
    page.payload = Some(runs::RunCommand::from(enqueue).to_any());
    book
}

#[cfg(test)]
#[path = "holder_gate.test.rs"]
mod tests;
