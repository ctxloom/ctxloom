//! DefaultAsker: tells the call that waits for an answer that its ask has ended, when the run records that it did. The call is the
//! door's, in the process that began the run: any other process, and a record read again after a crash, tells nobody.

use std::sync::Arc;

use run::domain::PermissionEnded;

use crate::domain::*;
use crate::Handling;

#[derive(Clone, Debug, Default)]
pub struct DefaultAsker {
    pub handling: Arc<Handling>,
}

type Said = Result<Outputs<AskerSends>, Bug>;
type Judged = Result<Verdict<Outputs<AskerSends>>, Bug>;

impl Asker for DefaultAsker {
    async fn permission_ended_verdict(&self, _: &PermissionEnded, _: &ReactorContext) -> Judged {
        Ok(match self.handling.active() {
            Some(_) => Verdict::Deliver,
            None => Verdict::Skip(Outputs::new()),
        })
    }

    /// The end is the run's, and recorded: telling the call twice changes nothing (the first end of an ask stands).
    async fn permission_ended(&self, event: &PermissionEnded, _: &ReactorContext) -> Said {
        if let Some(wiring) = self.handling.active() {
            wiring.desk.settle(&event.call, event.how, &event.option);
        }
        Ok(Outputs::new())
    }

    async fn stream_deleted_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_deleted(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }

    async fn stream_ended_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }
}
