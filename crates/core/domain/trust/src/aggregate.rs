//! The trust aggregate on angzarr-embedded's markup.

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Unrefusable};

use crate::refusal::plan_stale;
use crate::{
    GrantTrust, GrantTrustEmits, PlanStale, RevokeTrust, RevokeTrustEmits, TrustGranted,
    TrustRevoked, Trusted,
};

#[derive(Clone, Debug, Default)]
pub struct TrustAggregate {
    trust: Trusted,
}

impl TrustAggregate {
    /// The folded trust.
    pub fn state(&self) -> &Trusted {
        &self.trust
    }
}

impl TrustAggregate {
    /// Trust the project until revoked: refused stale when what the preview
    /// showed (`etag`) is not what is there now (`current_etag`), whether
    /// or not it is trusted already; trusting what is trusted records
    /// nothing more.
    fn decide_grant_trust(
        &self,
        cmd: GrantTrust,
        _ctx: &Context,
    ) -> Result<Option<TrustGranted>, Failed<PlanStale>> {
        if cmd.etag != cmd.current_etag {
            return Err(plan_stale(cmd.etag, cmd.current_etag));
        }
        if self.trust.trusted {
            return Ok(None);
        }
        Ok(Some(TrustGranted {
            name: cmd.name,
            project_id: cmd.project_id,
            actor: cmd.actor,
            etag: cmd.etag,
        }))
    }

    /// Take trust back; revoking what is not trusted records nothing.
    fn decide_revoke_trust(
        &self,
        cmd: RevokeTrust,
        _ctx: &Context,
    ) -> Result<Option<TrustRevoked>, Failed<Unrefusable>> {
        Ok(self.trust.trusted.then_some(TrustRevoked {
            name: cmd.name,
            project_id: cmd.project_id,
            actor: cmd.actor,
        }))
    }
}

/// The trust's generated interface: the proto declares each command's emits and
/// refusals, and the adapter registered by `register_trust` carries the rest.
impl crate::domain::Trust for TrustAggregate {
    fn grant_trust(
        &self,
        cmd: &GrantTrust,
        ctx: &Context,
    ) -> Result<GrantTrustEmits<Self>, Failed<PlanStale>> {
        self.decide_grant_trust(cmd.clone(), ctx)
            .map(|event| event.map_or_else(GrantTrustEmits::none, Into::into))
    }

    fn revoke_trust(
        &self,
        cmd: &RevokeTrust,
        ctx: &Context,
    ) -> Result<RevokeTrustEmits<Self>, Failed<Unrefusable>> {
        self.decide_revoke_trust(cmd.clone(), ctx)
            .map(|event| event.map_or_else(RevokeTrustEmits::none, Into::into))
    }

    fn apply_trust_granted(state: &mut Self, event: &TrustGranted, _page: &PageContext<'_>) {
        state.trust = Trusted {
            user: event.actor.user.clone(),
            name: event.name.clone(),
            project_id: event.project_id.clone(),
            trusted: true,
        };
    }

    fn apply_trust_revoked(state: &mut Self, event: &TrustRevoked, _page: &PageContext<'_>) {
        state.trust = Trusted {
            user: event.actor.user.clone(),
            name: event.name.clone(),
            project_id: event.project_id.clone(),
            trusted: false,
        };
    }

    /// Snapshots the folded trust as its anchor, which holds every field of it
    /// (the actor is the user who acted last).
    fn snapshot(&self) -> Option<crate::state_layer::TrustState> {
        Some(crate::state_layer::TrustState {
            name: self.trust.name.clone(),
            project_id: self.trust.project_id.clone(),
            trusted: self.trust.trusted,
            actor: crate::domain::Actor {
                user: self.trust.user.clone(),
            },
        })
    }

    fn restore(&mut self, anchor: crate::state_layer::TrustState) -> Result<(), Report> {
        self.trust = Trusted {
            name: anchor.name,
            project_id: anchor.project_id,
            trusted: anchor.trusted,
            user: anchor.actor.user,
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
