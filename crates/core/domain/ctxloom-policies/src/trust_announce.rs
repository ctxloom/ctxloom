//! The trust-announce policy: a trust granted or revoked is announced to the
//! viewers of the project's trust, as a change of the project's config.
//!
//! What a trust gates (the project's own settings, its `ctxloom` bundle, its
//! dotenv) is read through the project's config, so a run that drew on one of
//! the project's checkout trees holds a context built under the trust as it
//! was. `OpenViews` makes each such run a viewer of `projects/{harp}/trust`
//! (the event's own `name`), so the announcement reaches the sessions through
//! the path a library change takes, and each is owed one context redelivery.
//!
//! The event names the trust and the page it is recorded on, so the policy
//! reads nothing back. The change's id is the verdict and that page's
//! sequence, so each flip is a change of its own: a grant after a revoke is
//! owed again, and a resend of one event is the same announcement (the kernel
//! keys the command from this policy's `NAME` and the event).

use angzarr_embedded::markup::Outputs;
use tree_viewers::{tree_viewers_root, Announce, Change, TreeViewersRoot};
use trust::{TrustGranted, TrustRevoked};

use crate::domain::{
    AggregateRoot, AnnounceTrustChangePolicy, AnnounceTrustChangePolicySends, Bug, PolicyContext,
};

/// The path of a trust's announcement: the project's config, the file a
/// config change names (`sessions::touched` reads it as `config`).
pub(crate) const CONFIG_PATH: &str = "config.yaml";

/// `TrustGranted` or `TrustRevoked` → `Announce` on the project's trust.
#[derive(Clone, Debug, Default)]
pub struct AnnounceTrustChange;

impl AnnounceTrustChange {
    fn announce(
        trust: &str,
        verdict: &str,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTrustChangePolicySends>, Bug> {
        let seq = ctx.trigger().sequence.as_ref().map_or(0, |at| at.sequence);
        Ok(Outputs::new().send_to(
            TreeViewersRoot::of(tree_viewers_root(trust)),
            Announce {
                tree: trust.to_string(),
                seq,
                changes: vec![Change {
                    path: CONFIG_PATH.to_string(),
                    content_id: format!("{verdict}@{seq}"),
                }],
            },
        ))
    }
}

impl AnnounceTrustChangePolicy for AnnounceTrustChange {
    fn trust_granted(
        &self,
        event: &TrustGranted,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTrustChangePolicySends>, Bug> {
        Self::announce(&event.name, "trusted", ctx)
    }

    fn trust_revoked(
        &self,
        event: &TrustRevoked,
        ctx: &PolicyContext,
    ) -> Result<Outputs<AnnounceTrustChangePolicySends>, Bug> {
        Self::announce(&event.name, "untrusted", ctx)
    }
}

#[cfg(test)]
#[path = "trust_announce.test.rs"]
mod tests;
