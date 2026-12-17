//! The name-claim aggregate: one stream per session name, holding which
//! session has it (D5 Q1). Its root is the name's ([`crate::SessionName::root`],
//! owner 2026-11-12, slice 2 B3/re-root): the session's own stream root, in
//! the `session-names` domain, so a name is unique because a stream is.

use angzarr_embedded::markup::{Context, DomainMessage, Failed, PageContext, Report};

use crate::refusal::refuse;
use crate::{
    ClaimName, ClaimNameEmits, Claimed, NameClaimState, NamesTaken, ReleaseName, ReleaseNameEmits,
    ReleaseNameRefuses, Released, SessionRejection,
};

/// The claim aggregate: one name, folded from its stream.
#[derive(Clone, Debug, Default)]
pub struct NameClaimAggregate {
    claim: NameClaimState,
}

impl NameClaimAggregate {
    /// The folded claim.
    pub fn state(&self) -> &NameClaimState {
        &self.claim
    }
}
impl NameClaimAggregate {
    /// Take the name for a session; `None` when its holder asks again.
    fn claimed_by(&self, cmd: ClaimName) -> Result<Option<Claimed>, Failed<NamesTaken>> {
        if self.claim.session == cmd.session {
            return Ok(None);
        }
        if !self.claim.session.is_empty() {
            return Err(refuse!(
                SessionRejection,
                SessionRejection::NamesTaken { harp: cmd.harp },
                [NamesTaken{harp} => NamesTaken]
            ));
        }
        Ok(Some(Claimed {
            project_id: cmd.project_id,
            harp: cmd.harp,
            session: cmd.session,
        }))
    }

    /// Give the name back.
    fn released_by(&self, cmd: ReleaseName) -> Result<Released, Failed<ReleaseNameRefuses>> {
        if self.claim.session.is_empty() {
            return Err(refuse!(
                SessionRejection,
                SessionRejection::NoClaim,
                [NoClaim => NoClaim]
            ));
        }
        if self.claim.session != cmd.session {
            return Err(refuse!(
                SessionRejection,
                SessionRejection::NotHolder {
                    harp: self.claim.harp.clone(),
                },
                [NotHolder{harp} => NotHolder]
            ));
        }
        Ok(Released {})
    }
}

impl crate::name_claims::NameClaim for NameClaimAggregate {
    fn claim_name(
        &self,
        cmd: &ClaimName,
        _ctx: &Context,
    ) -> Result<ClaimNameEmits<Self>, Failed<NamesTaken>> {
        self.claimed_by(cmd.clone())
            .map(|claimed| claimed.map_or_else(ClaimNameEmits::none, Into::into))
    }

    fn release_name(
        &self,
        cmd: &ReleaseName,
        _ctx: &Context,
    ) -> Result<ReleaseNameEmits<Self>, Failed<ReleaseNameRefuses>> {
        self.released_by(cmd.clone()).map(Into::into)
    }

    fn apply_claimed(state: &mut Self, event: &Claimed, _page: &PageContext<'_>) {
        state.claim = NameClaimState {
            project_id: event.project_id.clone(),
            harp: event.harp.clone(),
            session: event.session.clone(),
            claimed: true,
        };
    }

    fn apply_released(state: &mut Self, _event: &Released, _page: &PageContext<'_>) {
        state.claim.session.clear();
    }

    /// Snapshots the folded state as its anchor, through the state's wire form:
    /// a state its anchor cannot hold (a required field not yet recorded) offers
    /// none, and the stream is replayed whole.
    fn snapshot(&self) -> Option<crate::name_claims_state_layer::NameClaimState> {
        <crate::name_claims_state_layer::NameClaimState as DomainMessage>::from_wire(
            self.claim.clone().into(),
        )
        .ok()
    }

    fn restore(
        &mut self,
        anchor: crate::name_claims_state_layer::NameClaimState,
    ) -> Result<(), Report> {
        self.claim =
            NameClaimState::try_from(anchor.to_wire()).map_err(|error| Report::of(&error))?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "names.test.rs"]
mod tests;
