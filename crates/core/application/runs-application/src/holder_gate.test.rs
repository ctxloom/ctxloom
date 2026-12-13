//! The holder gate (design 7.2): one bearer shape and one gate for the two
//! kinds of holder, a run and a site's station. A run's behaviour is the run
//! gate's own; a site has a closed allowlist of its own, is fenced by its
//! epoch, and may act for a run only inside that run's footprint.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use angzarr_coordinator::angzarr_ports::BoxFuture;
use angzarr_coordinator::{Arrival, BodyKind, Credential, Gate, Principal};
use angzarr_embedded::v1::{command_page, Command, CommandBook, CommandPage, Cover, Uuid};
use angzarr_embedded::Payload;
use library_tree::{tree_root, LibraryCommand, ReplaceFile, LIBRARY_DOMAIN};
use run_ports::{Bearer, HolderId, Token, TokenDigest, TokenSource};
use runs::{Footprint, GrantAccess, GrantOp, TreeGrant};
use sessions::LaunchChild;

use crate::gate::url;
use crate::holder_gate::{
    site_allowlist, station_attach_url, user_allowlist_recut, ActingRefused, Fronting, Holder,
    HolderGate, HolderPrincipal, HolderRecord, HolderRecords, RunPrincipal, SiteKind,
    SitePrincipal,
};
use crate::run_gate::{run_allowlist, ChildEvidence, ChildPlans, Issued, RunFacts};
use crate::{user_allowlist, Identity};

const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
const SITE: &str = "5f0c7a52-2222-5222-8222-000000000001";
const OTHER_SITE: &str = "5f0c7a52-2222-5222-8222-000000000002";
const OWN: &str = "projects/calm-otter/checkouts/amber-owl/library";
const OUTSIDE: &str = "users/me/library";

fn key() -> Token {
    Token::from_bytes([77; 32])
}

fn bootstrap() -> Token {
    Token::from_bytes([42; 32])
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<crate::OwnerPlace> {
        None
    }
}

struct Fixed;

impl TokenSource for Fixed {
    fn mint(&self) -> Token {
        key()
    }
}

/// The holders' records, in memory.
#[derive(Default)]
struct Records(Mutex<BTreeMap<HolderId, HolderRecord>>);

impl Records {
    fn set(&self, id: HolderId, record: HolderRecord) {
        self.0.lock().unwrap().insert(id, record);
    }

    fn edit(&self, id: &HolderId, change: impl FnOnce(&mut HolderRecord)) {
        change(self.0.lock().unwrap().get_mut(id).expect("held"));
    }
}

impl HolderRecords for Records {
    fn record<'a>(&'a self, holder: &'a HolderId) -> BoxFuture<'a, Option<HolderRecord>> {
        Box::pin(async move { self.0.lock().unwrap().get(holder).cloned() })
    }

    fn issue<'a>(&'a self, holder: &'a HolderId, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move {
            match self.0.lock().unwrap().get_mut(holder) {
                Some(record) if record.attach.is_none() => {
                    record.attach = Some(digest);
                    Issued::Recorded
                }
                _ => Issued::Already,
            }
        })
    }
}

fn grant(tree: &str, access: GrantAccess, ops: &[GrantOp]) -> TreeGrant {
    TreeGrant {
        tree: tree.to_string(),
        paths: vec!["content/".to_string()],
        access,
        ops: ops.to_vec(),
        etag_required: false,
        max_changes: 0,
        origin: "default".to_string(),
    }
}

fn footprint() -> Footprint {
    Footprint {
        trees: vec![
            grant(OWN, GrantAccess::Write, &[GrantOp::ReplaceFile]),
            grant(OUTSIDE, GrantAccess::Read, &[]),
        ],
    }
}

fn run_principal(fronted_by: Option<Fronting>, live: bool) -> RunPrincipal {
    RunPrincipal {
        facts: RunFacts {
            identity: Identity {
                run: Uuid::from_bytes([1; 16]),
                session: Uuid::from_bytes([2; 16]),
                incarnation: 1,
                harp: "owl".to_string(),
                depth: 0,
            },
            project_id: "calm-otter".to_string(),
        },
        delegation_limit: 3,
        footprint: Some(footprint()),
        fronted_by,
        live,
    }
}

fn run_record(principal: RunPrincipal) -> HolderRecord {
    HolderRecord {
        principal: HolderPrincipal::Run(principal),
        urls: vec![url::<runs::RecordRunnerStarted>()],
        bootstrap: bootstrap().digest(),
        attach: Some(key().digest()),
    }
}

fn site_record(epoch: u32, attach: Option<&Token>) -> HolderRecord {
    HolderRecord {
        principal: HolderPrincipal::Site(SitePrincipal {
            site: SITE.to_string(),
            kind: SiteKind::Host,
            epoch,
            trees: vec![OWN.to_string()],
        }),
        urls: vec!["type.example/ctxloom.station.v1.RecordOwedDone".to_string()],
        bootstrap: bootstrap().digest(),
        attach: attach.map(Token::digest),
    }
}

fn site() -> HolderId {
    HolderId::site(SITE)
}

fn run() -> HolderId {
    HolderId::run(RUN)
}

fn fronted(epoch: u32) -> Option<Fronting> {
    Some(Fronting {
        site: SITE.to_string(),
        epoch,
    })
}

fn gate_over(records: &Arc<Records>) -> HolderGate {
    HolderGate::new(
        Arc::clone(records) as Arc<dyn HolderRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    )
}

/// A site at epoch 2 holding its attach key, and a live run it fronts.
fn world() -> (Arc<Records>, HolderGate) {
    let records = Arc::new(Records::default());
    records.set(site(), site_record(2, Some(&key())));
    records.set(run(), run_record(run_principal(fronted(2), true)));
    let gate = gate_over(&records);
    (records, gate)
}

fn credential(holder: &HolderId, token: &Token) -> Credential {
    let bearer = Bearer::compose_for(holder, token);
    Credential::bearer(bearer.expose().as_bytes())
}

fn block<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

fn identify(gate: &HolderGate, credential: &Credential) -> Option<Principal<Holder>> {
    block(gate.identify(Arrival::Loopback, Some(credential))).ok()
}

fn station(principal: &Principal<Holder>) -> crate::holder_gate::Station {
    match principal.identity() {
        Holder::Site(station) => station.clone(),
        other => panic!("a station, not {other:?}"),
    }
}

fn allows(principal: &Principal<Holder>, kind: BodyKind, url: &str) -> bool {
    principal.allowlist().permits_body(kind, url).is_ok()
}

fn replace_book(tree: &str, path: &str) -> CommandBook {
    replace_book_on(tree, path, "b")
}

fn replace_book_on(tree: &str, path: &str, base_oid: &str) -> CommandBook {
    let command: LibraryCommand = ReplaceFile {
        name: tree.to_string(),
        path: path.to_string(),
        base_oid: base_oid.to_string(),
        new_oid: "n".to_string(),
        ..ReplaceFile::default()
    }
    .into();
    CommandBook {
        cover: Some(Cover {
            domain: LIBRARY_DOMAIN.to_string(),
            root: Some(tree_root(tree)),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(command.to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    }
}

/// A run's own bearer is admitted as that run with the run gate's allowlist: the gate over holders changes nothing a run could do.
#[test]
fn test_a_run_holder_is_admitted_with_the_run_allowlist() {
    let (_, gate) = world();
    let principal = identify(&gate, &credential(&run(), &key())).expect("admitted");
    assert!(matches!(principal.identity(), Holder::Run(_)));
    for url in [url::<LaunchChild>(), url::<runs::RequestGrant>()] {
        assert!(allows(&principal, BodyKind::Command, &url), "{url}");
    }
    assert!(allows(
        &principal,
        BodyKind::Fact,
        &url::<runs::RecordRunnerStarted>()
    ));
    assert!(!allows(
        &principal,
        BodyKind::Command,
        &url::<runs::EnqueueRun>()
    ));
    assert!(run_allowlist()
        .permits_body(BodyKind::Command, &url::<LaunchChild>())
        .is_ok());
}

/// A site's bearer is admitted as the site's station, at the epoch its record holds.
#[test]
fn test_a_site_holder_is_admitted_as_its_station() {
    let (_, gate) = world();
    let station = station(&identify(&gate, &credential(&site(), &key())).expect("admitted"));
    assert_eq!(station.site, SITE);
    assert_eq!(station.epoch, 2);
    assert_eq!(station.kind, SiteKind::Host);
}

/// The same root under the other kind is another holder: a run's key presented as a site's, and a site's as a run's, admit nobody.
#[test]
fn test_a_bearer_of_the_wrong_kind_admits_nobody() {
    let (records, gate) = world();
    assert!(identify(&gate, &credential(&HolderId::site(RUN), &key())).is_none());
    assert!(identify(&gate, &credential(&HolderId::run(SITE), &key())).is_none());
    records.set(HolderId::site(RUN), run_record(run_principal(None, true)));
    assert!(
        identify(&gate, &credential(&HolderId::site(RUN), &key())).is_none(),
        "a record whose principal is a run is not a site"
    );
}

/// A site's allowlist is its own closed list: the observation and capture facts, the owed-work facts its record names, the enqueue of a run, and nothing a run's list holds.
#[test]
fn test_a_stations_allowlist_is_closed_and_separate_from_a_runs() {
    let (_, gate) = world();
    let principal = identify(&gate, &credential(&site(), &key())).expect("admitted");
    assert!(allows(
        &principal,
        BodyKind::Command,
        &url::<runs::EnqueueRun>()
    ));
    for fact in [
        url::<runs::RecordRunnerStarted>(),
        url::<library_tree::RecordTreeObserved>(),
        url::<runs::RecordToolCall>(),
        "type.example/ctxloom.station.v1.RecordOwedDone".to_string(),
    ] {
        assert!(allows(&principal, BodyKind::Fact, &fact), "{fact}");
    }
    for command in [
        url::<LaunchChild>(),
        url::<sessions::SendMessage>(),
        url::<runs::RequestGrant>(),
        url::<library_tree::ReplaceFile>(),
        station_attach_url(),
    ] {
        assert!(
            !allows(&principal, BodyKind::Command, &command),
            "{command}"
        );
    }
    assert!(site_allowlist(&[])
        .permits_body(BodyKind::Command, &url::<runs::EnqueueRun>())
        .is_ok());
}

/// A station's own record may add facts to its list, never commands: a record that names the attach command as a url grants no command.
#[test]
fn test_a_record_adds_facts_never_commands() {
    let (records, gate) = world();
    records.edit(&site(), |record| {
        record.urls.push(station_attach_url());
    });
    let principal = identify(&gate, &credential(&site(), &key())).expect("admitted");
    assert!(!allows(
        &principal,
        BodyKind::Command,
        &station_attach_url()
    ));
}

/// Taking over a held site is the human's: no run and no station holds the attach command, and the re-cut user list is the one that does.
#[test]
fn test_take_over_is_the_users_alone() {
    let (_, gate) = world();
    let run_principal = identify(&gate, &credential(&run(), &key())).expect("a run");
    let site_principal = identify(&gate, &credential(&site(), &key())).expect("a site");
    for principal in [&run_principal, &site_principal] {
        assert!(!allows(principal, BodyKind::Command, &station_attach_url()));
    }
    let user = user_allowlist_recut(&[station_attach_url()]);
    assert!(user
        .permits_body(BodyKind::Command, &station_attach_url())
        .is_ok());
}

/// The re-cut user list: the library's commands and the step facts are out (a station sends them), the library's observation facts and everything else stay, and the station commands it is given are in. Today's list is not touched.
#[test]
fn test_the_user_recut_drops_library_commands_and_step_facts_only() {
    let today = user_allowlist();
    let recut = user_allowlist_recut(&[]);
    let gone = [
        (BodyKind::Command, url::<library_tree::ReplaceFile>()),
        (BodyKind::Command, url::<library_tree::TrashPath>()),
        (BodyKind::Fact, url::<library_tree::RecordStepDone>()),
        (BodyKind::Fact, url::<library_tree::RecordStepFailed>()),
    ];
    for (kind, url) in &gone {
        assert!(today.permits_body(*kind, url).is_ok(), "today: {url}");
        assert!(recut.permits_body(*kind, url).is_err(), "re-cut: {url}");
    }
    let kept = [
        (BodyKind::Fact, url::<library_tree::RecordTreeObserved>()),
        (BodyKind::Fact, url::<library_tree::RecordTreeListed>()),
        (BodyKind::Command, url::<sessions::SendMessage>()),
        (BodyKind::Command, url::<runs::RequestStop>()),
        (BodyKind::Fact, url::<runs::RecordLeaseTaken>()),
    ];
    for (kind, url) in &kept {
        assert!(recut.permits_body(*kind, url).is_ok(), "kept: {url}");
    }
}

/// The bootstrap exchange is a site's too: its bootstrap buys the attach key once, and is void after.
#[test]
fn test_a_sites_bootstrap_is_exchanged_once() {
    let records = Arc::new(Records::default());
    records.set(site(), site_record(1, None));
    let gate = gate_over(&records);
    let bootstrap_credential = credential(&site(), &bootstrap());
    assert!(
        identify(&gate, &bootstrap_credential).is_none(),
        "a bootstrap is no attach key"
    );
    assert!(block(gate.bootstrap(&bootstrap_credential)).is_ok());
    let attach = block(gate.exchange(&bootstrap_credential)).expect("exchanged");
    assert_eq!(
        attach.expose(),
        Bearer::compose_for(&site(), &key()).expose()
    );
    assert!(block(gate.exchange(&bootstrap_credential)).is_err());
    assert!(block(gate.bootstrap(&bootstrap_credential)).is_err());
    assert!(identify(&gate, &credential(&site(), &key())).is_some());
}

/// The epoch fences a site: a station admitted at an epoch is no longer valid once the site's moves on, and a key revoked fences it too.
#[test]
fn test_a_stale_epoch_is_unauthenticated() {
    let (records, gate) = world();
    let admitted = identify(&gate, &credential(&site(), &key())).expect("current");
    assert!(block(gate.still_valid(admitted.identity())));
    records.edit(&site(), |record| {
        record.principal = HolderPrincipal::Site(SitePrincipal {
            site: SITE.to_string(),
            kind: SiteKind::Host,
            epoch: 3,
            trees: Vec::new(),
        });
    });
    assert!(
        !block(gate.still_valid(admitted.identity())),
        "the old epoch is fenced mid-stream"
    );
    let renewed = identify(&gate, &credential(&site(), &key())).expect("a new admission");
    assert_eq!(
        station(&renewed).epoch,
        3,
        "a new admission is at the new epoch"
    );
    records.edit(&site(), |record| record.attach = None);
    assert!(!block(gate.still_valid(renewed.identity())));
    assert!(identify(&gate, &credential(&site(), &key())).is_none());
}

/// A station owns its own site's stream and its own trees, no other site's and no other tree.
#[test]
fn test_a_station_owns_its_own_streams_only() {
    let (_, gate) = world();
    let station = identify(&gate, &credential(&site(), &key())).expect("admitted");
    let owned = |cover: &Cover| gate.owns(station.identity(), cover);
    let site_cover = |site: &str| Cover {
        domain: station::STATION_DOMAIN.to_string(),
        root: Some(station::station_root(site)),
        edition: None,
    };
    let tree_cover = |tree: &str| Cover {
        domain: LIBRARY_DOMAIN.to_string(),
        root: Some(tree_root(tree)),
        edition: None,
    };
    assert!(owned(&site_cover(SITE)));
    let elsewhere = Cover {
        domain: sessions::SESSION_DOMAIN.to_string(),
        ..site_cover(SITE)
    };
    assert!(!owned(&elsewhere), "the site's root in another domain");
    assert!(!owned(&site_cover(OTHER_SITE)));
    assert!(owned(&tree_cover(OWN)));
    assert!(!owned(&tree_cover(OUTSIDE)));
}

/// Acting for a live run it fronts at its own epoch gives the run's own view, and the footprint check on it is the run's: inside the footprint is owned, outside is not.
#[test]
fn test_acting_for_a_run_is_judged_by_that_runs_footprint() {
    let (_, gate) = world();
    let station = station(&identify(&gate, &credential(&site(), &key())).unwrap());
    let runner = block(gate.acting_for(&station, RUN)).expect("acting");
    let holder = Holder::Run(runner.clone());
    let book = |tree: &str, path: &str| {
        let stamped = gate.stamp(&holder, replace_book(tree, path));
        gate.owns(&holder, &stamped.cover.expect("addressed"))
    };
    assert!(book(OWN, "content/a.md"));
    assert!(!book(OWN, "elsewhere/a.md"), "outside the path set");
    assert!(!book(OUTSIDE, "content/a.md"), "a read-only tree");
    assert!(!book("a/tree/nobody/granted", "content/a.md"), "no grant");
}

/// Each way acting for a run can be refused is forced: a run that is gone, not live, fronted by another site, fronted at another epoch, or fronted by none.
#[test]
fn test_acting_for_is_refused_unless_the_run_is_live_and_this_stations() {
    let (records, gate) = world();
    let station = station(&identify(&gate, &credential(&site(), &key())).unwrap());
    let refusal = |gate: &HolderGate| block(gate.acting_for(&station, RUN)).err();
    assert_eq!(
        block(gate.acting_for(&station, OTHER_SITE)).err(),
        Some(ActingRefused::NoSuchRun)
    );
    records.set(run(), run_record(run_principal(fronted(2), false)));
    assert_eq!(refusal(&gate), Some(ActingRefused::NotLive));
    records.set(
        run(),
        run_record(run_principal(
            Some(Fronting {
                site: OTHER_SITE.to_string(),
                epoch: 2,
            }),
            true,
        )),
    );
    assert_eq!(refusal(&gate), Some(ActingRefused::NotYours));
    records.set(run(), run_record(run_principal(fronted(1), true)));
    assert_eq!(refusal(&gate), Some(ActingRefused::NotYours));
    records.set(run(), run_record(run_principal(None, true)));
    assert_eq!(refusal(&gate), Some(ActingRefused::NotYours));
}

/// A station whose epoch is no longer the site's current one cannot act for a run, even one fronted at that old epoch.
#[test]
fn test_acting_for_by_a_fenced_station_is_refused() {
    let (records, gate) = world();
    let station = station(&identify(&gate, &credential(&site(), &key())).unwrap());
    records.edit(&site(), |record| {
        record.principal = HolderPrincipal::Site(SitePrincipal {
            site: SITE.to_string(),
            kind: SiteKind::Host,
            epoch: 3,
            trees: Vec::new(),
        });
    });
    assert_eq!(
        block(gate.acting_for(&station, RUN)).err(),
        Some(ActingRefused::Fenced)
    );
}

/// What the holder is told for a replace of `path` in `tree` with `base_oid`: the stable code, its class and its args, not a bare refusal.
fn refusal_of(
    footprint: Footprint,
    tree: &str,
    path: &str,
    base_oid: &str,
) -> Option<(String, crate::DenialClass, Vec<String>)> {
    use coded_diagnostic::Diagnostic;
    let (records, gate) = world();
    let mut principal = run_principal(fronted(2), true);
    principal.footprint = Some(footprint);
    records.set(run(), run_record(principal));
    let admitted = identify(&gate, &credential(&run(), &key())).expect("admitted");
    let book = replace_book_on(tree, path, base_oid);
    gate.refusal(admitted.identity(), &book).map(|denied| {
        (
            denied.code().to_string(),
            denied.class(),
            denied
                .args()
                .iter()
                .map(|(name, _)| name.to_string())
                .collect(),
        )
    })
}

/// A holder refused for want of a grant is told to ask: the code and the args naming the tree and path, class Ask.
#[test]
fn test_a_refusal_for_want_of_a_grant_carries_its_code_and_says_ask() {
    let (code, class, args) = refusal_of(footprint(), OWN, "elsewhere/a.md", "b").expect("refused");
    assert_eq!(code, "runs-application-footprint-path-outside");
    assert_eq!(class, crate::DenialClass::Ask);
    assert_eq!(args, ["tree", "path"]);
    let mut no_ops = footprint();
    no_ops.trees[0].ops.clear();
    let (code, class, _) = refusal_of(no_ops, OWN, "content/a.md", "b").expect("refused");
    assert_eq!(code, "runs-application-footprint-op-not-granted");
    assert_eq!(class, crate::DenialClass::Ask);
    let (code, class, _) = refusal_of(footprint(), OUTSIDE, "content/a.md", "b").expect("refused");
    assert_eq!(code, "runs-application-footprint-no-grant");
    assert_eq!(class, crate::DenialClass::Ask);
    let (code, class, _) =
        refusal_of(footprint(), "no/such/tree", "content/a.md", "b").expect("refused");
    assert_eq!(code, "runs-application-footprint-no-grant");
    assert_eq!(class, crate::DenialClass::Ask);
}

/// A replace that lacks the base its grant requires is told to plan again.
#[test]
fn test_a_refusal_for_a_missing_base_says_replan() {
    let mut needs_base = footprint();
    needs_base.trees[0].etag_required = true;
    let (code, class, _) = refusal_of(needs_base, OWN, "content/a.md", "").expect("refused");
    assert_eq!(code, "runs-application-footprint-base-oid-required");
    assert_eq!(class, crate::DenialClass::Replan);
}

/// A path no grant could cover is told never.
#[test]
fn test_a_refusal_for_a_path_that_is_not_plain_says_never() {
    let (code, class, _) = refusal_of(footprint(), OWN, "../escape", "b").expect("refused");
    assert_eq!(code, "runs-application-footprint-path-not-normal");
    assert_eq!(class, crate::DenialClass::Never);
}

/// A command inside the footprint is not refused.
#[test]
fn test_a_command_inside_the_footprint_has_no_refusal() {
    assert!(refusal_of(footprint(), OWN, "content/a.md", "b").is_none());
}

/// Every command URL any domain the daemon serves handles, and every fact URL: the universe a list's closure is read against.
fn universe() -> Vec<(BodyKind, String)> {
    use angzarr_embedded::Domain;
    let commands = <sessions::SessionAggregate as Domain>::Command::type_urls()
        .into_iter()
        .chain(<runs::RunAggregate as Domain>::Command::type_urls())
        .chain(<library_tree::LibraryAggregate as Domain>::Command::type_urls())
        .chain(<trust::TrustAggregate as Domain>::Command::type_urls())
        .chain(<station::StationAggregate as Domain>::Command::type_urls())
        .map(|url| (BodyKind::Command, url));
    let facts = <sessions::SessionAggregate as Domain>::Fact::type_urls()
        .into_iter()
        .chain(<runs::RunAggregate as Domain>::Fact::type_urls())
        .chain(<library_tree::LibraryAggregate as Domain>::Fact::type_urls())
        .map(|url| (BodyKind::Fact, url));
    commands.chain(facts).collect()
}

fn permitted(list: &angzarr_coordinator::Allowlist) -> Vec<(BodyKind, String)> {
    universe()
        .into_iter()
        .filter(|(kind, url)| list.permits_body(*kind, url).is_ok())
        .collect()
}

/// A run holder is exactly what the run gate admits on the same record: the same identity and, over every command and fact any domain handles, the same allowlist.
#[test]
fn test_a_run_holder_equals_the_run_gate_on_the_same_record() {
    use crate::{MemoryRunRecords, RunRecord, RunRecords};
    let (_, gate) = world();
    let admitted = identify(&gate, &credential(&run(), &key())).expect("admitted");
    let HolderPrincipalView(facts, limit, footprint) = view(&run_principal(fronted(2), true));
    let store = Arc::new(MemoryRunRecords::default());
    store.launched(
        RUN,
        RunRecord {
            facts,
            delegation_limit: limit,
            fact_urls: vec![url::<runs::RecordRunnerStarted>()],
            bootstrap: bootstrap().digest(),
            attach: Some(key().digest()),
            footprint,
        },
    );
    let run_gate = crate::RunGate::new(
        Arc::clone(&store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    );
    let by_run = block(run_gate.identify(Arrival::Loopback, Some(&credential(&run(), &key()))))
        .expect("admitted");
    let Holder::Run(runner) = admitted.identity() else {
        panic!("a run")
    };
    assert_eq!(runner, by_run.identity());
    assert_eq!(admitted.allowlist(), by_run.allowlist());
    assert_eq!(
        permitted(admitted.allowlist()),
        permitted(by_run.allowlist())
    );
}

struct HolderPrincipalView(RunFacts, u32, Option<Footprint>);

fn view(principal: &RunPrincipal) -> HolderPrincipalView {
    HolderPrincipalView(
        principal.facts.clone(),
        principal.delegation_limit,
        principal.footprint.clone(),
    )
}

/// The site list's commands are exactly the enqueue of a run, and its facts are exactly the library, capture and start facts plus the record's own: nothing else any domain handles.
#[test]
fn test_the_site_list_is_closed_as_an_exact_set() {
    let (_, gate) = world();
    let principal = identify(&gate, &credential(&site(), &key())).expect("admitted");
    let commands: Vec<String> = permitted(principal.allowlist())
        .into_iter()
        .filter(|(kind, _)| *kind == BodyKind::Command)
        .map(|(_, url)| url)
        .collect();
    assert_eq!(commands, vec![url::<runs::EnqueueRun>()]);
    let mut facts: Vec<String> = permitted(principal.allowlist())
        .into_iter()
        .filter(|(kind, _)| *kind == BodyKind::Fact)
        .map(|(_, url)| url)
        .collect();
    let mut expected: Vec<String> =
        <library_tree::LibraryAggregate as angzarr_embedded::Domain>::Fact::type_urls()
            .into_iter()
            .chain(crate::capture_fact_urls())
            .chain([url::<runs::RecordRunnerStarted>()])
            .collect();
    facts.sort();
    expected.sort();
    expected.dedup();
    assert_eq!(facts, expected);
}

/// Acting for a run gives that run's own view and nothing more: a tree the station may write but the run holds no grant on is not owned while acting, and the view equals the run's own runner.
#[test]
fn test_acting_for_never_unions_the_stations_trees_into_the_run() {
    const STATION_TREE: &str = "projects/calm-otter/checkouts/station-only/library";
    let (records, gate) = world();
    records.edit(&site(), |record| {
        if let HolderPrincipal::Site(site) = &mut record.principal {
            site.trees = vec![OWN.to_string(), STATION_TREE.to_string()];
        }
    });
    let station = station(&identify(&gate, &credential(&site(), &key())).unwrap());
    let runner = block(gate.acting_for(&station, RUN)).expect("acting");
    let HolderPrincipalView(facts, limit, footprint) = view(&run_principal(fronted(2), true));
    assert_eq!(runner, crate::Runner::of(facts, limit, footprint));
    let holder = Holder::Run(runner);
    let stamped = gate.stamp(&holder, replace_book(STATION_TREE, "content/a.md"));
    assert!(!gate.owns(&holder, &stamped.cover.expect("addressed")));
    assert!(gate
        .refusal(&holder, &replace_book(STATION_TREE, "content/a.md"))
        .is_some());
}

/// Each of the station's two conditions fences it alone: the site's epoch moving, and the attach key revoked at an unchanged epoch.
#[test]
fn test_each_condition_of_a_current_station_fences_it_alone() {
    let moved = |change: &dyn Fn(&mut HolderRecord)| {
        let (records, gate) = world();
        let admitted = identify(&gate, &credential(&site(), &key())).expect("current");
        assert!(block(gate.still_valid(admitted.identity())));
        records.edit(&site(), change);
        block(gate.still_valid(admitted.identity()))
    };
    assert!(
        !moved(&|record| {
            if let HolderPrincipal::Site(site) = &mut record.principal {
                site.epoch = 3;
            }
        }),
        "the site's epoch alone"
    );
    assert!(
        !moved(&|record| record.attach = None),
        "the key revoked alone"
    );
}

/// A bootstrap presented under the wrong kind is refused by the exchange itself: a run's record under a site's bearer, and a site's under a run's.
#[test]
fn test_an_exchange_under_the_wrong_kind_is_unauthenticated() {
    let records = Arc::new(Records::default());
    let mut unissued = run_record(run_principal(None, true));
    unissued.attach = None;
    records.set(run(), unissued);
    records.set(site(), site_record(1, None));
    // A record filed under one kind whose principal is the other's.
    let mut misfiled = run_record(run_principal(None, true));
    misfiled.attach = None;
    records.set(HolderId::site(RUN), misfiled);
    let mut misfiled = site_record(1, None);
    misfiled.attach = None;
    records.set(HolderId::run(SITE), misfiled);
    let gate = gate_over(&records);
    assert!(block(gate.exchange(&credential(&HolderId::site(RUN), &bootstrap()))).is_err());
    assert!(block(gate.bootstrap(&credential(&HolderId::site(RUN), &bootstrap()))).is_err());
    assert!(block(gate.exchange(&credential(&HolderId::run(SITE), &bootstrap()))).is_err());
    assert!(block(gate.exchange(&credential(&run(), &bootstrap()))).is_ok());
}

/// A station is never judged by `refusal` as if it were a run: a library command put to it is refused as one it must act for a run to send, never answered "no refusal".
#[test]
fn test_a_station_asked_directly_for_a_library_command_is_refused() {
    use coded_diagnostic::Diagnostic;
    let (_, gate) = world();
    let admitted = identify(&gate, &credential(&site(), &key())).expect("admitted");
    let denied = gate
        .refusal(admitted.identity(), &replace_book(OWN, "content/a.md"))
        .expect("refused");
    assert_eq!(denied.class(), crate::DenialClass::Never);
    assert_eq!(denied.code(), "runs-application-footprint-acting-required");
}

/// A station never supplies a run's footprint: its enqueue goes through the stamp with the footprint it carried cleared, so the run's footprint is the daemon's to stamp.
#[test]
fn test_a_stations_enqueue_loses_the_footprint_it_carried() {
    use angzarr_embedded::Payload;
    let (_, gate) = world();
    let admitted = identify(&gate, &credential(&site(), &key())).expect("admitted");
    let widened = runs::EnqueueRun {
        face: None,
        session: "projects/calm-otter/sessions/owl".to_string(),
        incarnation: 1,
        mode: runs::RunMode::Structured,
        prompt_given: true,
        engine: "claude-code".to_string(),
        drivable_engines: Vec::new(),
        credential: runs::CredentialEvidence::default(),
        fatal_findings: 0,
        fatal: Vec::new(),
        untrusted_settings: Vec::new(),
        grant: Some(runs::Grant {
            footprint: Some(footprint()),
            ..runs::Grant::default()
        }),
        spec: None,
        session_runtime: String::new(),
        owner: None,
        harp: "owl".to_string(),
        open_incarnation: Some(1),
        location: None,
    };
    let book = CommandBook {
        cover: Some(Cover {
            domain: runs::RUN_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Command(Command {
                payload: Some(runs::RunCommand::from(widened).to_any()),
                handling: None,
            })),
            ..CommandPage::default()
        }),
    };
    let stamped = gate.stamp(admitted.identity(), book);
    let Some(command_page::Body::Command(command)) = stamped.page.and_then(|page| page.body) else {
        panic!("a command")
    };
    let Some(Ok(runs::RunCommand::EnqueueRun(enqueue))) =
        command.payload.as_ref().map(runs::RunCommand::from_any)
    else {
        panic!("an enqueue")
    };
    assert_eq!(enqueue.grant.expect("the grant stays").footprint, None);
}

/// Every refusal sorts into exactly one class a runner acts on: ask, plan again, or never send it.
#[test]
fn test_every_denial_has_its_class() {
    use crate::{DenialClass::*, Denied};
    let tree = || "t".to_string();
    let path = || "p".to_string();
    let table = [
        (Denied::NoGrant { tree: tree() }, Ask),
        (
            Denied::PathOutside {
                tree: tree(),
                path: path(),
            },
            Ask,
        ),
        (
            Denied::OpNotGranted {
                tree: tree(),
                op: GrantOp::TrashPath,
            },
            Ask,
        ),
        (
            Denied::BaseOidRequired {
                tree: tree(),
                path: path(),
            },
            Replan,
        ),
        (Denied::PathNotNormal { path: path() }, Never),
        (Denied::NotARunsCommand, Never),
        (Denied::WrongStream { tree: tree() }, Never),
        (Denied::ActingRequired, Never),
    ];
    for (denied, class) in table {
        assert_eq!(denied.class(), class, "{denied:?}");
    }
}

/// The take-over command is the url every list is built with, and a real command of the station domain: no list can hold a spelling no book carries.
#[test]
fn test_the_attach_url_is_the_one_a_station_command_carries() {
    use angzarr_embedded::Domain;
    assert_eq!(station_attach_url(), url::<station::AttachStation>());
    assert!(
        <station::StationAggregate as Domain>::Command::type_urls().contains(&station_attach_url())
    );
}

/// A station presenting the run it acts for is admitted as that run's own view, allowed the library's commands alone: never the session commands of a run's own list, and never a station's facts.
#[test]
fn test_a_station_acting_for_a_run_is_admitted_as_its_footprint_alone() {
    let (_, gate) = world();
    let station_key = credential(&site(), &key());
    let admitted =
        block(gate.admit(Arrival::Loopback, Some(&station_key), Some(RUN))).expect("acting");
    let Holder::Acting { runner, by } = admitted.identity() else {
        panic!("a run's view held by its station")
    };
    assert_eq!((by.site.as_str(), by.epoch), (SITE, 2));
    assert_eq!(runner.identity().run, Uuid::from_bytes([1; 16]));
    assert!(allows(
        &admitted,
        BodyKind::Command,
        &url::<library_tree::ReplaceFile>()
    ));
    assert!(!allows(&admitted, BodyKind::Command, &url::<LaunchChild>()));
    assert!(!allows(
        &admitted,
        BodyKind::Fact,
        &url::<runs::RecordRunnerStarted>()
    ));
    let holder = admitted.identity();
    let stamped = gate.stamp(holder, replace_book(OWN, "content/a.md"));
    assert!(gate.owns(holder, &stamped.cover.expect("addressed")));
    let stamped = gate.stamp(holder, replace_book(OWN, "elsewhere/a.md"));
    assert!(!gate.owns(holder, &stamped.cover.expect("addressed")));
}

/// Acting for is refused whole, as unauthenticated, when the run is not this station's, and when it is asked by a run, whose request field is never read.
#[test]
fn test_acting_for_is_unauthenticated_unless_a_current_station_asks_for_its_own_run() {
    let (records, gate) = world();
    let station_key = credential(&site(), &key());
    let run_key = credential(&run(), &key());
    assert!(block(gate.admit(Arrival::Loopback, Some(&station_key), Some(OTHER_SITE))).is_err());
    assert!(
        block(gate.admit(Arrival::Loopback, Some(&run_key), Some(RUN))).is_err(),
        "a run does not act for a run"
    );
    records.set(run(), run_record(run_principal(fronted(1), true)));
    assert!(block(gate.admit(Arrival::Loopback, Some(&station_key), Some(RUN))).is_err());
}

/// With no run named, a holder is admitted as itself, exactly as `identify` says.
#[test]
fn test_admit_without_acting_for_is_identify() {
    let (_, gate) = world();
    for holder in [site(), run()] {
        let presented = credential(&holder, &key());
        let admitted = block(gate.admit(Arrival::Loopback, Some(&presented), None)).expect("in");
        let identified = identify(&gate, &presented).expect("in");
        assert_eq!(admitted.identity(), identified.identity());
        assert_eq!(admitted.allowlist(), identified.allowlist());
    }
}

/// A stream opened acting for a run is fenced with its station: once the station's epoch moves on, or its key is revoked, the acting principal is no longer valid and the next call on the stream is refused.
#[test]
fn test_a_stream_acting_for_a_run_is_fenced_when_its_station_is() {
    let acting = |change: &dyn Fn(&mut HolderRecord)| {
        let (records, gate) = world();
        let station_key = credential(&site(), &key());
        let opened =
            block(gate.admit(Arrival::Loopback, Some(&station_key), Some(RUN))).expect("acting");
        assert!(
            block(gate.still_valid(opened.identity())),
            "valid while the station is"
        );
        records.edit(&site(), change);
        block(gate.still_valid(opened.identity()))
    };
    assert!(
        !acting(&|record| {
            if let HolderPrincipal::Site(site) = &mut record.principal {
                site.epoch = 3;
            }
        }),
        "the station's epoch moved"
    );
    assert!(
        !acting(&|record| record.attach = None),
        "the station's key revoked"
    );
}

/// The gate for one request names the run it acts for: identifying through it admits a current station as that run's view held by the station, and a request that names none admits as `identify` does.
#[test]
fn test_the_gate_for_a_request_admits_what_admit_does() {
    let (_, gate) = world();
    let station_key = credential(&site(), &key());
    let acting = gate.acting(Some(RUN.to_string()));
    let admitted = block(acting.identify(Arrival::Loopback, Some(&station_key))).expect("acting");
    assert!(matches!(admitted.identity(), Holder::Acting { .. }));
    let plain = gate.acting(None);
    let own = block(plain.identify(Arrival::Loopback, Some(&credential(&run(), &key())))).unwrap();
    assert!(matches!(own.identity(), Holder::Run(_)));
    assert!(
        block(acting.identify(Arrival::Loopback, Some(&credential(&run(), &key())))).is_err(),
        "a run does not act for a run"
    );
}

/// A gate over the run records alone admits runs as the run gate does and holds no site.
#[test]
fn test_a_gate_over_run_records_alone_admits_runs_and_no_site() {
    use crate::{MemoryRunRecords, RunRecord, RunRecords};
    let store = Arc::new(MemoryRunRecords::default());
    let HolderPrincipalView(facts, limit, footprint) = view(&run_principal(None, true));
    store.launched(
        RUN,
        RunRecord {
            facts,
            delegation_limit: limit,
            fact_urls: Vec::new(),
            bootstrap: bootstrap().digest(),
            attach: Some(key().digest()),
            footprint,
        },
    );
    let gate = HolderGate::over_runs(
        Arc::clone(&store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Fixed),
    );
    assert!(matches!(
        identify(&gate, &credential(&run(), &key()))
            .expect("a run")
            .identity(),
        Holder::Run(_)
    ));
    assert!(identify(&gate, &credential(&site(), &key())).is_none());
}

/// A station acting for a run may send exactly the five library commands a run's list holds, read from every command any domain handles, and no fact: its list is not "every library command".
#[test]
fn test_the_acting_list_is_exactly_the_runs_five_library_commands() {
    let (_, gate) = world();
    let station_key = credential(&site(), &key());
    let acting =
        block(gate.admit(Arrival::Loopback, Some(&station_key), Some(RUN))).expect("acting");
    let permitted: Vec<(BodyKind, String)> = permitted(acting.allowlist());
    let mut commands: Vec<String> = permitted
        .iter()
        .filter(|(kind, _)| *kind == BodyKind::Command)
        .map(|(_, url)| url.clone())
        .collect();
    let mut wanted = vec![
        url::<library_tree::ReplaceFile>(),
        url::<library_tree::CreateDirectory>(),
        url::<library_tree::TrashPath>(),
        url::<library_tree::MovePath>(),
        url::<library_tree::RunSequence>(),
    ];
    commands.sort();
    wanted.sort();
    assert_eq!(commands, wanted);
    assert!(
        permitted.iter().all(|(kind, _)| *kind == BodyKind::Command),
        "no fact"
    );
    let purge = url::<library_tree::PurgeTrash>();
    assert!(!allows(&acting, BodyKind::Command, &purge));
}

/// No run is fronted by a station until a run records its site: the run records of a store of runs alone name none, so acting for one is refused, and the day a run does must change this on purpose.
#[test]
fn test_a_run_record_over_run_records_is_fronted_by_no_station() {
    use crate::{MemoryRunRecords, RunRecord, RunRecords};
    let store = Arc::new(MemoryRunRecords::default());
    let HolderPrincipalView(facts, limit, footprint) = view(&run_principal(None, true));
    store.launched(
        RUN,
        RunRecord {
            facts,
            delegation_limit: limit,
            fact_urls: Vec::new(),
            bootstrap: bootstrap().digest(),
            attach: Some(key().digest()),
            footprint,
        },
    );
    let held =
        block(super::RunsAsHolders(store as Arc<dyn RunRecords>).record(&run())).expect("a record");
    let HolderPrincipal::Run(principal) = held.principal else {
        panic!("a run")
    };
    assert_eq!(principal.fronted_by, None);
    assert!(principal.live);
}
