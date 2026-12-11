use std::convert::Infallible;
use std::future::{ready, Ready};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use angzarr_coordinator::Arrival;
use tonic::body::Body;
use tonic::codegen::http::{Request, Response};
use tonic::codegen::Service;
use tonic::server::NamedService;

use super::Arrived;

/// A service that keeps the arrival it was called under.
#[derive(Clone, Default)]
struct Echo(Arc<Mutex<Option<Arrival>>>);

impl NamedService for Echo {
    const NAME: &'static str = "test.Echo";
}

impl Service<Request<Body>> for Echo {
    type Response = Response<Body>;
    type Error = Infallible;
    type Future = Ready<Result<Response<Body>, Infallible>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Infallible>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: Request<Body>) -> Self::Future {
        *self.0.lock().unwrap() = request.extensions().get::<Arrival>().copied();
        ready(Ok(Response::new(Body::empty())))
    }
}

/// A request through the wrapper carries the loopback arrival for a gate in front of a service to
/// read, because `local-serve` listens only on loopback.
#[tokio::test]
async fn a_request_through_the_wrapper_arrives_on_loopback() {
    let echo = Echo::default();
    let mut served = Arrived::new(echo.clone());
    let request = Request::new(Body::empty());
    assert!(request.extensions().get::<Arrival>().is_none());
    served.call(request).await.unwrap();
    assert_eq!(*echo.0.lock().unwrap(), Some(Arrival::Loopback));
}

/// The wrapper is the service it wraps, by name, so clients address it under the same gRPC service
/// name.
#[test]
fn the_wrapper_serves_under_the_wrapped_services_name() {
    assert_eq!(<Arrived<Echo> as NamedService>::NAME, "test.Echo");
}
