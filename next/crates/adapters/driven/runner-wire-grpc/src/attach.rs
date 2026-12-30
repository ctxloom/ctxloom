//! The runner's end of an `Attach`: it opens the call at the door, and inside it serves what the daemon calls it with. The connection that
//! the call carries is ordinary HTTP/2 in which this process is the SERVER.

use futures::StreamExt as _;
use runner_wire::wire::runner_door_client::RunnerDoorClient;
use runner_wire::{AskError, Carrying, MAX_MESSAGE};
use tonic::service::Routes;
use tonic::transport::Server;
use tonic::Code;

use crate::GrpcAsks;

impl GrpcAsks {
    /// Attaches to the daemon as this run's worker and serves `routes` to it until the attachment ends: the daemon let go, the
    /// connection was cut, or a later attachment of the same worker replaced this one. The runner attaches again when it wants to be
    /// reached again, from the record as it is then.
    pub async fn attach(&self, routes: Routes) -> Result<(), AskError> {
        let (channel, key) = self.link.channel().await?;
        let mut client =
            RunnerDoorClient::with_interceptor(channel, local_dial::BearerInterceptor::new(&key))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE);
        let (near, outbound, mut carrying) = Carrying::open();
        let answered = tokio::time::timeout(self.within, client.attach(outbound)).await;
        let inbound = match answered {
            Err(_) => {
                return Err(AskError::NoAnswer {
                    within: self.within,
                })
            }
            Ok(Ok(response)) => response.into_inner(),
            Ok(Err(status)) => {
                self.link.forget();
                return Err(match status.code() {
                    Code::DeadlineExceeded => AskError::NoAnswer {
                        within: self.within,
                    },
                    Code::Unavailable | Code::Cancelled => AskError::DaemonAway,
                    other => AskError::Connection {
                        why: format!("the door answered {other:?}"),
                    },
                });
            }
        };
        carrying.start(inbound);
        // The one connection is all there is to serve: the incoming stream stays open (its end would end the connection), and the
        // server stops when the connection's own end is seen.
        let one = futures::stream::once(std::future::ready(Ok::<_, std::io::Error>(near)))
            .chain(futures::stream::pending());
        let served = Server::builder()
            .add_routes(routes)
            .serve_with_incoming_shutdown(one, carrying.ended())
            .await;
        drop(carrying);
        served.map_err(|e| AskError::Connection { why: e.to_string() })
    }
}
