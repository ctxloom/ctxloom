//! The station aggregate on angzarr-embedded's markup.

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Unrefusable};

use crate::refusal::refuse;
use crate::state::apply;
use crate::{
    AttachStation, AttachStationEmits, AttachStationRefuses, Bug, RecordStationCredential,
    RecordStationCredentialEmits, ReportRelease, ReportReleaseEmits, RetireStation,
    RetireStationEmits, Station, StationAttached, StationCredentialIssued, StationCredentialKind,
    StationCredentialRevoked, StationEvent, StationRejection, StationReleased, StationRetired,
    DIGEST_LEN,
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

    fn fold(&mut self, event: StationEvent, page: &PageContext<'_>) {
        let _ = page;
        apply(&mut self.station, &event);
    }
}

/// The revocation of the site's attach key.
fn revoked(site: &str) -> StationCredentialRevoked {
    StationCredentialRevoked {
        site: site.to_string(),
    }
}

impl StationAggregate {
    /// A station asks to hold the site's attachment. Decided on the stream's
    /// own state and the evidence in the command, in this order: a retired
    /// site refuses; the proof must be the unspent bootstrap's digest. An
    /// attachment still recorded is the dead predecessor's (the attaching
    /// station holds the site's lock, which the kernel frees at a holder's
    /// death), so it is replaced, its attach key with it. Two attaches racing
    /// are decided in the stream's order, so the second finds the bootstrap
    /// spent.
    fn decide_attach_station(
        &self,
        cmd: AttachStation,
        _ctx: &Context,
    ) -> Result<StationAttached, Failed<AttachStationRefuses>> {
        let held = &self.station;
        let refused = |rejection| {
            refuse!(
                StationRejection,
                rejection,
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
        Ok(StationAttached {
            site: cmd.site,
            kind: cmd.kind,
            parent: cmd.parent,
        })
    }

    /// The site is gone: a live attachment is revoked, and nothing attaches
    /// again. Retiring a retired site records nothing.
    fn decide_retire_station(
        &self,
        cmd: RetireStation,
        _ctx: &Context,
    ) -> Result<RetireStationEmits<Self>, Failed<Unrefusable>> {
        let held = &self.station;
        let retired = StationRetired {
            site: cmd.site.clone(),
        };
        Ok(match (held.retired, held.attached) {
            (true, _) => RetireStationEmits::none(),
            (false, false) => retired.into(),
            (false, true) => RetireStationEmits::from(revoked(&cmd.site)).and(retired),
        })
    }

    /// The digest of a credential issued for the site's station, once. A
    /// bootstrap is recorded replacing an
    /// unspent one; an attach key once per attach while that attachment is held.
    /// A digest is a SHA-256, never a token.
    fn decide_record_station_credential(
        &self,
        fact: RecordStationCredential,
        _ctx: &Context,
    ) -> Result<Option<StationCredentialIssued>, Bug> {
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
        Ok(due.then_some(StationCredentialIssued {
            site: fact.site,
            kind: fact.kind,
            digest: fact.digest,
        }))
    }

    /// The station is gone (a clean exit, or the daemon's dropped connection
    /// to it): records nothing while none is held.
    fn decide_report_release(
        &self,
        fact: ReportRelease,
        _ctx: &Context,
    ) -> Result<ReportReleaseEmits, Bug> {
        if !self.station.attached {
            return Ok(ReportReleaseEmits::none());
        }
        Ok(ReportReleaseEmits::from(StationReleased {
            site: fact.site.clone(),
        })
        .and(revoked(&fact.site)))
    }
}

/// The station's generated interface: the proto declares each command's and
/// fact's emits and refusals, and the adapter registered by `register_station`
/// carries the rest.
impl crate::domain::Station for StationAggregate {
    fn attach_station(
        &self,
        cmd: &AttachStation,
        ctx: &Context,
    ) -> Result<AttachStationEmits<Self>, Failed<AttachStationRefuses>> {
        self.decide_attach_station(cmd.clone(), ctx).map(Into::into)
    }

    fn retire_station(
        &self,
        cmd: &RetireStation,
        ctx: &Context,
    ) -> Result<RetireStationEmits<Self>, Failed<Unrefusable>> {
        self.decide_retire_station(cmd.clone(), ctx)
    }

    fn record_station_credential(
        &self,
        fact: &RecordStationCredential,
        ctx: &Context,
    ) -> Result<RecordStationCredentialEmits, Bug> {
        self.decide_record_station_credential(fact.clone(), ctx)
            .map(|event| event.map_or_else(RecordStationCredentialEmits::none, Into::into))
    }

    fn report_release(
        &self,
        fact: &ReportRelease,
        ctx: &Context,
    ) -> Result<ReportReleaseEmits, Bug> {
        self.decide_report_release(fact.clone(), ctx)
    }

    fn apply_station_attached(state: &mut Self, event: &StationAttached, page: &PageContext<'_>) {
        state.fold(event.clone().into(), page);
    }

    fn apply_station_released(state: &mut Self, event: &StationReleased, page: &PageContext<'_>) {
        state.fold(event.clone().into(), page);
    }

    fn apply_station_credential_revoked(
        state: &mut Self,
        event: &StationCredentialRevoked,
        page: &PageContext<'_>,
    ) {
        state.fold(event.clone().into(), page);
    }

    fn apply_station_credential_issued(
        state: &mut Self,
        event: &StationCredentialIssued,
        page: &PageContext<'_>,
    ) {
        state.fold(event.clone().into(), page);
    }

    fn apply_station_retired(state: &mut Self, event: &StationRetired, page: &PageContext<'_>) {
        state.fold(event.clone().into(), page);
    }

    /// Snapshots the folded attachment as its anchor, which holds every field of
    /// it.
    fn snapshot(&self) -> Option<crate::state_layer::StationState> {
        let station = &self.station;
        Some(crate::state_layer::StationState {
            site: station.site.clone(),
            attached: station.attached,
            bootstrap_digest: station.bootstrap_digest.clone(),
            bootstrap_spent: station.bootstrap_spent,
            attach_digest: station.attach_digest.clone(),
            retired: station.retired,
        })
    }

    fn restore(&mut self, anchor: crate::state_layer::StationState) -> Result<(), Report> {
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

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
