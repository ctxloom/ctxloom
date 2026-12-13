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
    AttachStation, BootstrapInvalid, DaemonStartMissing, RecordLapse, RecordStationCredential,
    ReportRelease, RetireStation, SiteRetired, StaleEpoch, Station, StationAttached,
    StationCommand, StationCredentialIssued, StationCredentialKind, StationCredentialRevoked,
    StationEvent, StationHeld, StationLapsed, StationRejection, StationReleased, StationRetired,
    StationTakenOver, TtlInvalid, DIGEST_LEN,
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
        apply(
            &mut self.station,
            &event,
            page.meta.and_then(|meta| meta.recorded_at),
        );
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
            epoch: station.epoch,
            attached: station.attached,
            ttl_seconds: station.ttl_seconds,
            expires: station.expires,
            bootstrap_digest: station.bootstrap_digest.clone(),
            bootstrap_spent: station.bootstrap_spent,
            attach_digest: station.attach_digest.clone(),
            retired: station.retired,
        })
    }

    fn restore(&mut self, anchor: Self::Anchor) -> Result<(), Report> {
        self.station = Station {
            site: anchor.site,
            epoch: anchor.epoch,
            attached: anchor.attached,
            ttl_seconds: anchor.ttl_seconds,
            expires: anchor.expires,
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

/// The revocation of the attach key of `epoch`.
fn revoked(site: &str, epoch: u32) -> Any {
    pack_message(&StationCredentialRevoked {
        site: site.to_string(),
        epoch,
    })
}

#[aggregate(domain = "station", command = StationCommand, event = StationEvent)]
impl StationAggregate {
    /// A station asks to hold the site's attachment. Decided on the stream's
    /// own state and the evidence in the command, in this order: a retired
    /// site refuses; a held site refuses unless the human takes it over or the
    /// daemon found its holder silent, which end the old attachment in the
    /// same decision; a view of another epoch than the site's refuses as
    /// stale; the proof must be the unspent bootstrap's digest; the
    /// time must be above zero. Two attaches racing are decided in the
    /// stream's order, so the second finds the first's attachment held.
    #[handles_cmd(
        AttachStation,
        refuses(
            StationHeld,
            StaleEpoch,
            BootstrapInvalid,
            TtlInvalid,
            SiteRetired,
            DaemonStartMissing
        )
    )]
    fn attach(
        &self,
        cmd: AttachStation,
        ctx: &Context,
    ) -> Result<Emit<Self>, Failed<Refuses<Self, AttachStation>>> {
        let held = &self.station;
        let refused = |rejection| {
            refuse!(
                StationRejection,
                rejection,
                Refuses<Self, AttachStation>,
                [
                    StationHeld{epoch} => StationHeld,
                    StaleEpoch{seen, current} => StaleEpoch,
                    BootstrapInvalid => BootstrapInvalid,
                    TtlInvalid => TtlInvalid,
                    SiteRetired{site} => SiteRetired,
                    DaemonStartMissing => DaemonStartMissing,
                ]
            )
        };
        if held.retired {
            return Err(refused(StationRejection::SiteRetired { site: cmd.site }));
        }
        // Renewals never move the attachment's expiry, so silence is judged only
        // against the daemon's start: evidence of it without the start is refused.
        if cmd.holder_silent && cmd.daemon_started.is_none() {
            return Err(refused(StationRejection::DaemonStartMissing));
        }
        // A held site refuses first, so the loser of two racing attaches (both
        // decided on the same view) finds it held, as it is; a takeover or an
        // attach over a silent holder is decided on the epoch its caller saw.
        // A holder is silent by the daemon's evidence only once the later of its
        // expiry and the daemon's start plus its time has passed (`RecordLapse`'s
        // fence): a restarted daemon has heard no renewal and sees every holder
        // silent. The human's takeover needs no such wait.
        let at = ctx.recorded_at();
        let silent = cmd.holder_silent
            && held
                .lapse_due(cmd.daemon_started)
                .is_none_or(|due| (at.seconds, at.nanos) >= (due.seconds, due.nanos));
        let ends_old = held.attached && (cmd.take_over || silent);
        if held.attached && !ends_old {
            return Err(refused(StationRejection::StationHeld { epoch: held.epoch }));
        }
        if cmd.seen_epoch != held.epoch {
            return Err(refused(StationRejection::StaleEpoch {
                seen: cmd.seen_epoch,
                current: held.epoch,
            }));
        }
        if !held.bootstrap_unspent() || cmd.proof != held.bootstrap_digest {
            return Err(refused(StationRejection::BootstrapInvalid));
        }
        if cmd.ttl_seconds == 0 {
            return Err(refused(StationRejection::TtlInvalid));
        }
        let site = cmd.site;
        let old = held.epoch;
        let revoked = || StationCredentialRevoked {
            site: site.clone(),
            epoch: old,
        };
        let attached = StationAttached {
            site: site.clone(),
            epoch: old + 1,
            ttl_seconds: cmd.ttl_seconds,
            kind: cmd.kind,
            parent: cmd.parent,
            request: cmd.request,
        };
        Ok(match (ends_old, cmd.take_over) {
            (false, _) => Emit::of(attached),
            (true, true) => Emit::of((
                StationTakenOver {
                    site: site.clone(),
                    epoch: old,
                },
                revoked(),
                attached,
            )),
            (true, false) => Emit::of((
                StationLapsed {
                    site: site.clone(),
                    epoch: old,
                },
                revoked(),
                attached,
            )),
        })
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
            (false, true) => Emit::of((
                StationCredentialRevoked {
                    site: cmd.site,
                    epoch: held.epoch,
                },
                retired,
            )),
        })
    }

    /// The digest of a credential issued for the site's station, once. A
    /// bootstrap is recorded for the epoch the attach will take, replacing an
    /// unspent one; an attach key once per epoch while that attachment is held.
    /// A digest is a SHA-256, never a token.
    #[handles_fact(RecordStationCredential)]
    fn credential(
        &self,
        fact: RecordStationCredential,
        ctx: &Context,
    ) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let held = &self.station;
        let (due, epoch) = match fact.kind {
            // A bootstrap replaces an unspent one (a launch that died before attaching
            // leaves the relaunch its own); the unspent one again records nothing.
            StationCredentialKind::Bootstrap => (
                !(held.bootstrap_unspent() && held.bootstrap_digest == fact.digest),
                held.epoch + 1,
            ),
            StationCredentialKind::Attach => {
                (held.attached && held.attach_digest.is_empty(), held.epoch)
            }
        };
        let due = due && !held.retired && fact.digest.len() == DIGEST_LEN;
        recorded(due.then(|| {
            pack_message(&StationCredentialIssued {
                site: fact.site,
                epoch,
                kind: fact.kind,
                digest: fact.digest,
            })
        }))
    }

    /// The daemon's liveness watch found the holder of `epoch` silent past its
    /// time. Records nothing for another epoch than the attachment held, for
    /// an attachment no longer held, or for a lapse recorded before the later
    /// of the expiry and the recording daemon's start plus the time.
    #[handles_fact(RecordLapse)]
    fn lapsed(&self, fact: RecordLapse, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let held = &self.station;
        if !held.attached || fact.epoch != held.epoch {
            return recorded(None);
        }
        let at = ctx.recorded_at();
        let early = held
            .lapse_due(fact.daemon_started)
            .is_some_and(|due| (at.seconds, at.nanos) < (due.seconds, due.nanos));
        if early {
            return recorded(None);
        }
        recorded([
            pack_message(&StationLapsed {
                site: fact.site.clone(),
                epoch: held.epoch,
            }),
            revoked(&fact.site, held.epoch),
        ])
    }

    /// The station's clean exit at `epoch`: records nothing for another
    /// epoch than the attachment held, or for none held.
    #[handles_fact(ReportRelease)]
    fn released(&self, fact: ReportRelease, ctx: &Context) -> Result<FactEmit<Self>, Bug> {
        let _ = ctx;
        let held = &self.station;
        if !held.attached || fact.epoch != held.epoch {
            return recorded(None);
        }
        recorded([
            pack_message(&StationReleased {
                site: fact.site.clone(),
                epoch: held.epoch,
            }),
            revoked(&fact.site, held.epoch),
        ])
    }

    #[applies(StationAttached)]
    fn attached(&mut self, event: StationAttached, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationTakenOver)]
    fn taken_over(&mut self, event: StationTakenOver, page: &PageContext) {
        self.fold(event.into(), page);
    }

    #[applies(StationLapsed)]
    fn lapse_applied(&mut self, event: StationLapsed, page: &PageContext) {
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
