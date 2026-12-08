use std::{collections::btree_map::Entry, marker::PhantomData, sync::Arc};

use http::Method;
use serde::{de::DeserializeOwned, Serialize};
use worth_query_decl::facade::{
    application_query::{ApplicationQueryBinding, ApplicationQueryScopeResolution},
    application_schema::{observed::WorthObservedChannel, ApplicationSchema},
};
use worth_query_host::{
    facade::{primary_graph::WorthQueryApplicationProjection, WorthQuerySessionQuery},
    InstallableProgram,
};

use super::{HttpExtract, HttpQueryRoute, HttpRouteBuildError, RouteKind, WorthHttpRouterBuilder};
use crate::realtime::{
    Binding, LiveQuery, LiveStreamPolicy, Marker, ObservedChannel, Row, SocketRoute, SourceFactory,
    SseRoute, WebSocketSubprotocol,
};

impl<S: ApplicationSchema + 'static, P: InstallableProgram<Schema = S> + 'static>
    WorthHttpRouterBuilder<S, P>
{
    /// Serve current snapshots of an installed whole-result live query as SSE.
    ///
    /// The route authenticates and admits the query before responding. Reconnects
    /// with an authenticated `Last-Event-ID` continue the peer sequence with a
    /// freshly admitted current snapshot. Cursors are process-local and carry
    /// no query history. Clear an invalid cursor to start a new subscription.
    ///
    /// ```
    /// use std::time::Duration;
    /// use worth_http::facade::{HttpExtract, HttpQueryRoute, WorthHttpRouter};
    /// use worth_http::facade::streaming::{BackpressurePolicy, LiveStreamPolicy};
    /// # use worth_query_decl::facade::application_query::{
    /// #     ApplicationQueryBinding, ApplicationQueryIntent, ApplicationQueryScopeResolution,
    /// # };
    /// # use worth_query_decl::facade::application_schema::{
    /// #     ApplicationSchema, ApplicationStructuredValueBinding,
    /// # };
    /// # use worth_query_host::{
    /// #     InstallableProgram,
    /// #     facade::{WorthQuerySessionQuery, primary_graph::WorthQueryApplicationProjection},
    /// # };
    /// # type Binding<S, Q> = <Q as ApplicationQueryIntent<S>>::Binding;
    /// # type Row<S, Q> = <<Binding<S, Q> as ApplicationQueryBinding<S>>::ResultBinding
    /// #     as ApplicationStructuredValueBinding>::Value;
    /// # fn routes<S, P, Q, E>(extractor: E)
    /// # where
    /// #     S: ApplicationSchema + 'static,
    /// #     P: InstallableProgram<Schema = S> + HttpQueryRoute<Q> + 'static,
    /// #     Q: WorthQuerySessionQuery<S> + Clone + 'static,
    /// #     E: HttpExtract<Q>,
    /// #     <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding:
    /// #         ApplicationQueryScopeResolution<S,
    /// #             <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity>,
    /// #     Row<S, Q>: WorthQueryApplicationProjection<
    /// #         S, <Binding<S, Q> as ApplicationQueryBinding<S>>::Query,
    /// #     > + Send + serde::Serialize,
    /// # {
    /// let policy = LiveStreamPolicy {
    ///     backpressure: BackpressurePolicy::CoalesceLatest { max_buffered_frames: 1 },
    ///     heartbeat_interval: Duration::from_secs(15),
    ///     max_connection_lifetime: None,
    /// };
    /// let router = WorthHttpRouter::<S, P>::builder()
    ///     .route_live_sse::<Q, _>("/documents/{document}/live", extractor, policy)
    ///     .build()
    ///     .unwrap();
    /// # let _ = router;
    /// # }
    /// ```
    pub fn route_live_sse<Q, E>(
        mut self,
        path: &str,
        extractor: E,
        policy: LiveStreamPolicy,
    ) -> Self
    where
        P: HttpQueryRoute<Q>,
        Q: WorthQuerySessionQuery<S> + Clone + 'static,
        E: HttpExtract<Q>,
        <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + Serialize,
    {
        self.check_policy(policy);
        self.push(
            Method::GET,
            path,
            RouteKind::Sse(Box::new(SseRoute {
                extractor,
                policy,
                query: PhantomData,
            })),
        )
    }

    /// Expose an installed whole-result live query on subsequently mounted sockets.
    pub fn websocket_query<Q>(self, name: &str) -> Self
    where
        P: HttpQueryRoute<Q>,
        Q: WorthQuerySessionQuery<S> + DeserializeOwned + 'static,
        <Binding<S, Q> as ApplicationQueryBinding<S>>::ScopeBinding:
            ApplicationQueryScopeResolution<
                S,
                <Binding<S, Q> as ApplicationQueryBinding<S>>::PrincipalIdentity,
            >,
        Row<S, Q>: WorthQueryApplicationProjection<S, Marker<S, Q>> + Send + Serialize,
    {
        self.socket_source(name, LiveQuery::<Q>(PhantomData))
    }

    /// Expose read-only keyed observations on subsequently mounted sockets.
    /// The channel's installed ability governs every read.
    pub fn websocket_observed<C>(self, name: &str) -> Self
    where
        C: WorthObservedChannel<S>,
        C::Key: DeserializeOwned,
        C::Value: Serialize,
    {
        self.socket_source(name, ObservedChannel::<C>(PhantomData))
    }

    /// Serve the registered live and observed sources over an authenticated HTTP/1.1 upgrade.
    ///
    /// Clients offer `worth.reactive.v1` and send JSON text messages
    /// `{"op":"subscribe","id":1,"source":"documents","input":{"document":42}}`
    /// or `{"op":"unsubscribe","id":1}`. A socket holds up to 16 subscriptions.
    /// The server sends `{"type":"snapshot","id":1,"data":...}`, `refused` or
    /// `unsubscribed` messages. Live data is a complete row array. Observed
    /// data has a `state` of `fresh`, `stale`, or `absent`. Close codes
    /// 4003 and 4008 indicate revocation and lag respectively.
    ///
    /// ```
    /// use std::time::Duration;
    /// use worth_http::facade::WorthHttpRouter;
    /// use worth_http::facade::streaming::{
    ///     BackpressurePolicy, LiveStreamPolicy, WebSocketSubprotocol,
    /// };
    /// # use worth_query_host::InstallableProgram;
    /// # fn routes<P: InstallableProgram + 'static>()
    /// # where P::Schema: 'static
    /// # {
    /// let policy = LiveStreamPolicy {
    ///     backpressure: BackpressurePolicy::DisconnectOnLag { max_buffered_frames: 8 },
    ///     heartbeat_interval: Duration::from_secs(15),
    ///     max_connection_lifetime: Some(Duration::from_secs(3600)),
    /// };
    /// let router = WorthHttpRouter::<P::Schema, P>::builder()
    ///     .route_websocket("/v1/ws", WebSocketSubprotocol::WorthReactiveV1, policy)
    ///     .build()
    ///     .unwrap();
    /// # let _ = router;
    /// # }
    /// ```
    pub fn route_websocket(
        mut self,
        path: &str,
        subprotocol: WebSocketSubprotocol,
        policy: LiveStreamPolicy,
    ) -> Self {
        self.check_policy(policy);
        let sources = Arc::new(self.socket_sources.clone());
        self.push(
            Method::GET,
            path,
            RouteKind::Socket(SocketRoute {
                subprotocol,
                policy,
                sources,
            }),
        )
    }

    fn socket_source(mut self, name: &str, source: impl SourceFactory<P> + 'static) -> Self {
        match self.socket_sources.entry(name.to_owned()) {
            Entry::Vacant(entry) => {
                entry.insert(Arc::new(source));
            }
            Entry::Occupied(_) => {
                self.error
                    .get_or_insert(HttpRouteBuildError::DuplicateWebSocketSource);
            }
        }
        self
    }

    fn check_policy(&mut self, policy: LiveStreamPolicy) {
        if !policy.is_valid() {
            self.error
                .get_or_insert(HttpRouteBuildError::InvalidStreamPolicy);
        }
    }
}
