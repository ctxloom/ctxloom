//! A service that declares the arrival of every request it is called with.
//! angzarr's listener inserted the declaration into each request; a gate in
//! front of a service reads it ([`angzarr_coordinator_grpc::arrival_of`]),
//! and a request without one is [`Arrival::Ip`], the arrival that reaches
//! least. `local-serve` listens on loopback alone and declares none, so each
//! service the daemon serves is wrapped here.

use std::task::{Context, Poll};

use angzarr_coordinator::Arrival;
use tonic::body::Body;
use tonic::codegen::http::{Request, Response};
use tonic::codegen::Service;
use tonic::server::NamedService;

/// `S`, called with every request marked [`Arrival::Loopback`].
#[derive(Clone)]
pub struct Arrived<S>(S);

impl<S> Arrived<S> {
    pub(crate) fn new(service: S) -> Arrived<S> {
        Arrived(service)
    }
}

impl<S> Service<Request<Body>> for Arrived<S>
where
    S: Service<Request<Body>, Response = Response<Body>>,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = S::Future;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, mut request: Request<Body>) -> S::Future {
        request.extensions_mut().insert(Arrival::Loopback);
        self.0.call(request)
    }
}

impl<S: NamedService> NamedService for Arrived<S> {
    const NAME: &'static str = S::NAME;
}

#[cfg(test)]
#[path = "arrived.test.rs"]
mod tests;
