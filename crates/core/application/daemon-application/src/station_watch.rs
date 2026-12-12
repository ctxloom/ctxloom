//! The daemon's side of a station's attachment: it watches the attachments
//! stations hold (a holder it has not heard from within its time has its
//! lapse recorded, which ends the attachment and revokes its credential) and
//! records nothing for one that renews. A station's being alive is the
//! liveness's, in memory, keyed `station:<site>:<epoch>`, never an event; a
//! restarted daemon rebuilds it by seeing the live attachments (each is given
//! its time from the first sight of it) and hearing the next renewals. The
//! aggregate fences the lapse itself, from the later of the attachment's
//! expiry and the recording daemon's start plus its time.

use std::sync::Arc;

use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{command_page, CommandBook, CommandPage, Cover, Fact, FactOrigin};
use angzarr_embedded::{Any, Timestamp};
use run_ports::Edge;
use runs_application::Facts;

use crate::daemon::Daemon;
use crate::Open;

/// What the holder of a station's attachment begins with.
const STATION_HOLDERS: &str = "station:";

/// The liveness holder of the attachment of `site` at `epoch`.
pub(crate) fn station_holder(site: &str, epoch: u32) -> String {
    format!("station:{site}:{epoch}")
}

/// The lapse of the attachment of `site` at `epoch`, which the daemon's
/// liveness watch found silent (`station:<site>:<epoch>:lapsed`).
pub(crate) fn station_lapsed_book(
    site: &str,
    epoch: u32,
    daemon_started: Option<Timestamp>,
) -> CommandBook {
    let fact = station::RecordLapse {
        site: site.to_string(),
        epoch,
        daemon_started,
    };
    CommandBook {
        cover: Some(Cover {
            domain: station::STATION_DOMAIN.to_string(),
            root: Some(station::station_root(site)),
            edition: None,
        }),
        page: Some(CommandPage {
            body: Some(command_page::Body::Fact(Fact {
                payload: Some(Any::from_msg(&fact.to_wire()).expect("a wire message encodes")),
                origin: Some(FactOrigin {
                    external_id: format!("{}:lapsed", station_holder(site, epoch)),
                    description: String::new(),
                }),
            })),
            ..CommandPage::default()
        }),
    }
}

impl<E: Edge + 'static> Daemon<E> {
    /// Record the lapse of each attachment the station index holds live whose
    /// holder the station liveness has not heard from within the
    /// attachment's time. Nothing is recorded for a holder that is alive: its
    /// renewals reach the liveness and no further. A lapse found again before
    /// the index folds it is the same keyed fact, a DUPLICATE. Whether it
    /// recorded any.
    pub(crate) async fn watch_stations(&mut self) -> bool {
        let Some(liveness) = self.liveness.as_ref() else {
            return false;
        };
        let live = self.stations.projector().index().live_sites();
        let open: Vec<Open> = live
            .iter()
            .map(|row| Open {
                run: row.site.clone(),
                holder: station_holder(&row.site, row.epoch),
                ttl_seconds: row.ttl_seconds,
            })
            .collect();
        let lapsed = liveness.lapsed_within(STATION_HOLDERS, &open);
        let facts = Facts::new(Arc::clone(&self.edge));
        for (site, holder) in &lapsed {
            let Some(row) = live.iter().find(|row| row.site == *site) else {
                continue;
            };
            let book = station_lapsed_book(site, row.epoch, self.started);
            if let Err(error) = facts.lease(book).await {
                (self.say)(&format!("{holder}: its lapse not recorded: {error:?}"));
            }
        }
        !lapsed.is_empty()
    }
}
