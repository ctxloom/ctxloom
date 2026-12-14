//! The station aggregate on angzarr-embedded's markup.

use angzarr_embedded::markup::{
    pack_message, Bug, Context, Emit, FactEmit, Failed, PageContext, Refuses, Report, Snapshots,
    Unrefusable,
};
use angzarr_embedded::Any;
use angzarr_embedded_macros::{aggregate, applies, handles_cmd, handles_fact};

use crate::refusal::refuse;
use crate::state::apply;
use crate::{
    AttachStation, BootstrapInvalid, RecordStationCredential, ReportRelease, RetireStation,
    SiteRetired, Station, StationAttached, StationCommand, StationCredentialIssued,
    StationCredentialKind, StationCredentialRevoked, StationEvent, StationRejection,
    StationReleased, StationRetired, DIGEST_LEN,
};

#[derive(Clone, Debug, Default)]
pub struct StationAggregate {
    station: Station,
}

impl StationAggregate {
    /// The folded attachment.
    pub fn state(&self) -> &Station {
        &self.station
    }

    fn fold(&mut self, event: StationEvent, page: &PageContext) {
        let _ = page;
        apply(&mut self.station, &event);
    }
}

/// Snapshots the folded attachment as its anchor, which holds every field of
/// it.
impl Snapshots for StationAggregate {
    type Anchor = crate::generated::StationState;

    fn snapshot(&self) -> Option<Self::Anchor> {
        let station = &self.station;
        Some(crate::generated::StationState {
            site: station.site.clone(),
            attached: station.attached,
            bootstrap_digest: station.bootstrap_digest.clone(),
            bootstrap_spent: station.bootstrap_spent,
            attach_digest: station.attach_digest.clone(),
            retired: station.retired,
        })
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.station = Station {
            site: anchor.site,
            attached: anchor.attached,
            bootstrap_digest: anchor.bootstrap_digest,
            bootstrap_spent: anchor.bootstrap_spent,
            attach_digest: anchor.attach_digest,
            retired: anchor.retired,
        };
        Ok(())
    }
}

/// `event` recorded for the facts' answer, or nothing.
fn recorded<I: IntoIterator<Item = Any>>(events: I) -> Result<FactEmit<StationAggregate>, Bug> {
    Ok(FactEmit::of(events))
}

/// The revocation of the site's attach key.
fn revoked(site: &str) -> Any {
    pack_message(&StationCredentialRevoked {
        site: site.to_string(),
    })
}

#[aggregate(domain = "station", command = StationCommand, event = StationEvent)]
impl StationAggregate {
    /// A station asks to hold the site's attachment. Decided on the stream's
    /// own state and the evidence in the command, in this order: a retired
    /// site refuses; the proof must be the unspent bootstrap's digest. An
    /// attachment still recorded is the dead predecessor's (the attaching
    /// station holds the site's lock, which the kernel frees at a holder's
    /// death), so it is replaced, its attach key with it. Two attaches racing
    /// are decided in the stream's order, so the second finds the bootstrap
    /// spent.
    #[handles_cmd(AttachStation, refuses(BootstrapInvalid, SiteRetired))]
    fn attach(
        &self,
        cmd: AttachStation,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, AttachStation>>> {
        let _ = ctx;
        let held = &self.station;
        let refused = |rejection| {
            refuse!(
                StationRejection,
                rejection,
                Refuses<Self, AttachStation>,
                [
                    BootstrapInvalid => BootstrapInvalid,
                    SiteRetired{site} => SiteRetired,
                ]
            )
        };
        if held.retired {
            return Err(refused(StationRejection::SiteRetired { site: cmd.site }));
        }
        if !held.bootstrap_unspent() || cmd.proof != held.bootstrap_digest {
            return Err(refused(StationRejection::BootstrapInvalid));
        }
        Ok(Emit::of(StationAttached {
            site: cmd.site,
            kind: cmd.kind,
            parent: cmd.parent,
        }))
    }

    /// The site is gone: a live attachment is revoked, and nothing attaches
    /// again. Retiring a retired site records nothing.
    #[handles_cmd(RetireStation)]
    fn retire(&self, cmd: RetireStation, ctx: &Context) -> Result<Emit<Self>, Failed<Unrefusable>> {
        let _ = ctx;
        let held = &self.station;
        let retired = StationRetired {
            site: cmd.site.clone(),
        };
        Ok(match (held.retired, held.attached) {
            (true, _) => Emit::of(None::<StationRetired>),
            (false, false) => Emit::of(retired),
            (false, true) => Emit::of((StationCredentialRevoked { site: cmd.site }, retired)),
        })
    }

    /// The digest of a credential issued for the site's station, once. A
    /// bootstrap is recorded replacing an
    /// unspent one; an attach key once per attach while that attachment is held.
    /// A digest is a SHA-256, never a token.
    #[handles_fact(RecordStationCredential)]
    fn credential(
        &self,
        fact: RecordStationCredential,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let held = &self.station;
        let due = match fact.kind {
            // A bootstrap replaces an unspent one (a launch that died before attaching
            // leaves the relaunch its own); the unspent one again records nothing.
            StationCredentialKind::Bootstrap => {
                !(held.bootstrap_unspent() && held.bootstrap_digest == fact.digest)
            }
            StationCredentialKind::Attach => held.attached && held.attach_digest.is_empty(),
        };
        let due = due && !held.retired && fact.digest.len() == DIGEST_LEN;
        recorded(due.then(|| {
            pack_message(&StationCredentialIssued {
                site: fact.site,
                kind: fact.kind,
                digest: fact.digest,
            })
        }))
    }

    /// The station is gone (a clean exit, or the daemon's dropped connection
    /// to it): records nothing while none is held.
    #[handles_fact(ReportRelease)]
    fn released(&self, fact: ReportRelease, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let held = &self.station;
        if !held.attached {
            return recorded(None);
        }
        recorded([
            pack_message(&StationReleased {
                site: fact.site.clone(),
            }),
            revoked(&fact.site),
        ])
    }

    #[applies(StationAttached)]
    fn attached(&mut self, event: StationAttached, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationReleased)]
    fn release_applied(&mut self, event: StationReleased, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationCredentialRevoked)]
    fn revoked(&mut self, event: StationCredentialRevoked, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationCredentialIssued)]
    fn issued(&mut self, event: StationCredentialIssued, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationRetired)]
    fn retired(&mut self, event: StationRetired, page: &PageContext) {
        self.fold(event.into(), page);
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
