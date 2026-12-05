//! The two ends of the bridge between the daemon API's packages
//! ([`crate::Lifts`]), each generated from the table of the second package's
//! methods (`v2_unary!`, `v2_streaming!`): [`Lifting`] serves
//! `ctxloom.v2`'s `CtxloomService` by any server of `ctxloom.v1`'s
//! `Ctxloom` (the daemon's, or a test's), and [`ClientV2`] is a client of
//! `ctxloom.v2` that speaks `ctxloom.v1`'s messages, with the methods of
//! `ctxloom.v1`'s client. So each end is written once for every method.

#[cfg(feature = "server")]
mod serving {
    use std::future::Future;

    use tonic::codegen::{BoxStream, Pin};
    use tonic::{Request, Response, Status};

    use crate::service::ctxloom_server::Ctxloom;
    use crate::service::v2::ctxloom_service_server::CtxloomService;
    use crate::{status_to_v2, Lifted, Lifts};

    /// `ctxloom.v2`'s service over a server of `ctxloom.v1`'s: a request is
    /// lifted to the first package's message and handed to `inner`, whose
    /// answer is lifted back, a refusal in its status named in `ctxloom.v2`.
    /// The metadata and extensions of a request and of an answer cross as
    /// they are.
    pub struct Lifting<S> {
        inner: S,
        unreadable: fn(Lifted) -> Status,
        unliftable: fn(Lifted) -> Status,
    }

    impl<S> Lifting<S> {
        /// `inner` as the second package's service. `unreadable` is the
        /// status a request that does not lift is answered; `unliftable`
        /// the one an answer that does not is (the server's own fault): the
        /// caller names them, which the infrastructure tree owns.
        pub fn new(
            inner: S,
            unreadable: fn(Lifted) -> Status,
            unliftable: fn(Lifted) -> Status,
        ) -> Lifting<S> {
            Lifting {
                inner,
                unreadable,
                unliftable,
            }
        }
    }

    macro_rules! lifted_unary {
        ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
            $(
                fn $method<'life0, 'async_trait>(
                    &'life0 self,
                    request: Request<crate::v2::$request>,
                ) -> Pin<
                    Box<
                        dyn Future<Output = Result<Response<crate::v2::$response>, Status>>
                            + Send
                            + 'async_trait,
                    >,
                >
                where
                    'life0: 'async_trait,
                    Self: 'async_trait,
                {
                    Box::pin(async move {
                        let (metadata, extensions, message) = request.into_parts();
                        let message = Lifts::into_v1(message).map_err(self.unreadable)?;
                        let response = <S as Ctxloom>::$method(
                            &self.inner,
                            Request::from_parts(metadata, extensions, message),
                        )
                        .await
                        .map_err(status_to_v2)?;
                        let (metadata, body, extensions) = response.into_parts();
                        let body = Lifts::from_v1(body).map_err(self.unliftable)?;
                        Ok(Response::from_parts(metadata, body, extensions))
                    })
                }
            )*
        };
    }

    macro_rules! lifted_streaming {
        ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
            $(
                fn $method<'life0, 'async_trait>(
                    &'life0 self,
                    request: Request<crate::v2::$request>,
                ) -> Pin<
                    Box<
                        dyn Future<
                                Output = Result<Response<BoxStream<crate::v2::$response>>, Status>,
                            > + Send
                            + 'async_trait,
                    >,
                >
                where
                    'life0: 'async_trait,
                    Self: 'async_trait,
                {
                    Box::pin(async move {
                        use tonic::codegen::tokio_stream::StreamExt;
                        let unliftable = self.unliftable;
                        let (metadata, extensions, message) = request.into_parts();
                        let message = Lifts::into_v1(message).map_err(self.unreadable)?;
                        let response = <S as Ctxloom>::$method(
                            &self.inner,
                            Request::from_parts(metadata, extensions, message),
                        )
                        .await
                        .map_err(status_to_v2)?;
                        let (metadata, body, extensions) = response.into_parts();
                        let lifted: BoxStream<crate::v2::$response> =
                            Box::pin(body.map(move |item| {
                                Lifts::from_v1(item.map_err(status_to_v2)?).map_err(unliftable)
                            }));
                        Ok(Response::from_parts(metadata, lifted, extensions))
                    })
                }
            )*
        };
    }

    #[tonic::async_trait]
    impl<S: Ctxloom> CtxloomService for Lifting<S> {
        crate::bridge::v2_unary!(lifted_unary);
        crate::bridge::v2_streaming!(lifted_streaming);
    }
}

#[cfg(feature = "server")]
pub use serving::Lifting;

#[cfg(feature = "client")]
mod calling {
    use tonic::client::GrpcService;
    use tonic::codegen::{Body, Bytes, StdError};
    use tonic::{Request, Response, Status};

    use crate::service::v2::ctxloom_service_client::CtxloomServiceClient;
    use crate::{status_to_v1, Lifted, Lifts};

    /// A server stream of `ctxloom.v2` messages `W` read as the first
    /// package's `T`: what a streaming method of [`ClientV2`] answers.
    pub struct LiftedStream<W, T> {
        inner: tonic::codec::Streaming<W>,
        unliftable: fn(Lifted) -> Status,
        _read: std::marker::PhantomData<fn() -> T>,
    }

    impl<W, T> LiftedStream<W, T>
    where
        W: prost::Message + Default + Lifts<V1 = T> + 'static,
    {
        /// The next message of the stream, lifted; none at its end. A
        /// message that does not lift ends it as the failure the client's
        /// `unliftable` says.
        pub async fn message(&mut self) -> Result<Option<T>, Status> {
            match self.inner.message().await {
                Ok(Some(wire)) => wire.into_v1().map(Some).map_err(self.unliftable),
                Ok(None) => Ok(None),
                Err(status) => Err(status_to_v1(status)),
            }
        }
    }

    /// A client of `ctxloom.v2`'s `CtxloomService`, with the calls of
    /// `ctxloom.v1`'s `Ctxloom` client: each takes the first package's
    /// request and answers the first package's message, a refusal in its
    /// status named as the core reads it.
    pub struct ClientV2<T> {
        inner: CtxloomServiceClient<T>,
        unliftable: fn(Lifted) -> Status,
    }

    impl<T> ClientV2<T>
    where
        T: GrpcService<tonic::body::Body>,
        T::Error: Into<StdError>,
        T::ResponseBody: Body<Data = Bytes> + Send + 'static,
        <T::ResponseBody as Body>::Error: Into<StdError> + Send,
    {
        /// The client over `channel`; `unliftable` is the status an answer
        /// that does not lift to the first package's message is read as.
        pub fn new(channel: T, unliftable: fn(Lifted) -> Status) -> ClientV2<T> {
            ClientV2 {
                inner: CtxloomServiceClient::new(channel),
                unliftable,
            }
        }
    }

    macro_rules! lifted_calls {
        ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
            $(
                /// The call, as `ctxloom.v1`'s client makes it.
                pub async fn $method(
                    &mut self,
                    request: Request<<crate::v2::$request as Lifts>::V1>,
                ) -> Result<Response<<crate::v2::$response as Lifts>::V1>, Status> {
                    let (metadata, extensions, message) = request.into_parts();
                    let message = <crate::v2::$request as Lifts>::from_v1(message)
                        .map_err(self.unliftable)?;
                    let response = self
                        .inner
                        .$method(Request::from_parts(metadata, extensions, message))
                        .await
                        .map_err(status_to_v1)?;
                    let (metadata, body, extensions) = response.into_parts();
                    let body = body.into_v1().map_err(self.unliftable)?;
                    Ok(Response::from_parts(metadata, body, extensions))
                }
            )*
        };
    }

    macro_rules! lifted_stream_calls {
        ($($method:ident ($rpc:ident) $request:ident => $response:ident),* $(,)?) => {
            $(
                /// The streaming call, as `ctxloom.v1`'s client makes it,
                /// its messages lifted as they are read.
                pub async fn $method(
                    &mut self,
                    request: Request<<crate::v2::$request as Lifts>::V1>,
                ) -> Result<
                    Response<LiftedStream<crate::v2::$response, <crate::v2::$response as Lifts>::V1>>,
                    Status,
                > {
                    let (metadata, extensions, message) = request.into_parts();
                    let message = <crate::v2::$request as Lifts>::from_v1(message)
                        .map_err(self.unliftable)?;
                    let response = self
                        .inner
                        .$method(Request::from_parts(metadata, extensions, message))
                        .await
                        .map_err(status_to_v1)?;
                    let (metadata, body, extensions) = response.into_parts();
                    Ok(Response::from_parts(
                        metadata,
                        LiftedStream {
                            inner: body,
                            unliftable: self.unliftable,
                            _read: std::marker::PhantomData,
                        },
                        extensions,
                    ))
                }
            )*
        };
    }

    impl<T> ClientV2<T>
    where
        T: GrpcService<tonic::body::Body>,
        T::Error: Into<StdError>,
        T::ResponseBody: Body<Data = Bytes> + Send + 'static,
        <T::ResponseBody as Body>::Error: Into<StdError> + Send,
    {
        crate::bridge::v2_unary!(lifted_calls);
        crate::bridge::v2_streaming!(lifted_stream_calls);
    }
}

#[cfg(feature = "client")]
pub use calling::{ClientV2, LiftedStream};
