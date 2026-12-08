use std::str::FromStr;
use std::sync::Arc;
use std::{any::TypeId, collections::BTreeMap};

use http::Method;
use serde::Serialize;
use worth_query_decl::facade::{
    application_operation::{
        ApplicationMutationBinding, ApplicationMutationIntent, ApplicationMutationScopeResolution,
        BranchedMutationBinding, NoApplicationMutationSource,
    },
    application_schema::ApplicationSchema,
};
use worth_query_host::{
    facade::{
        primary_graph::WorthQueryInboundVerifierHandle, WorthQueryAutoIdempotencyKey,
        WorthQuerySessionQuery,
    },
    InstallableProgram,
};

use super::{
    action::ActionEndpoint,
    endpoint::{Route, RouteKind},
    inbound::{json_receipt, HttpInboundOutcome, InboundEndpoint},
    query::QueryEndpoint,
    radix::{valid_pattern, Radix},
    HttpActionRoute, HttpExtract, HttpInboundRoute, HttpQueryRoute, WorthHttpRouter,
};
use crate::{
    protocol::{HttpResponse, IntoHttpProblem, ProblemDetails},
    realtime::SocketSources,
};

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum HttpRouteBuildError {
    DuplicateRoute,
    InvalidPattern,
    MissingRouteForAnonymousOptIn,
    SessionPrincipalRequired,
    MissingInboundVerifier,
    DuplicateInboundVerifier,
    InvalidStreamPolicy,
    DuplicateWebSocketSource,
    DownloadExtractorReadsBody,
    InvalidUploadLimits,
    InvalidMultipartLimits,
}

/// Declares a program's RPC routes relative to the selected HTTP mount.
pub trait HttpRpcProgram: InstallableProgram {
    fn mount_rpc(
        router: WorthHttpRouterBuilder<Self::Schema, Self>,
        prefix: &str,
    ) -> WorthHttpRouterBuilder<Self::Schema, Self>;
}

pub struct WorthHttpRouterBuilder<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    routes: Vec<(Method, Route<S, P>)>,
    inbound: BTreeMap<TypeId, WorthQueryInboundVerifierHandle>,
    pub(crate) error: Option<HttpRouteBuildError>,
    pub(super) socket_sources: SocketSources<P>,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouterBuilder<S, P> {
    pub(super) fn new() -> Self {
        Self {
            routes: Vec::new(),
            inbound: BTreeMap::new(),
            error: None,
            socket_sources: SocketSources::new(),
        }
    }

    pub fn mount_program_rpc(self, prefix: &str) -> Self
    where
        P: HttpRpcProgram,
    {
        P::mount_rpc(self, prefix)
    }

    pub fn route_action<A, E>(self, method: Method, path: &str, extractor: E) -> Self
    where
        P: HttpActionRoute<A>,
        A: ApplicationMutationIntent<S> + Clone + Send + Sync + 'static,
        E: HttpExtract<A>,
        A::Binding: BranchedMutationBinding<S, SourceExpectation = NoApplicationMutationSource>,
        <A::Binding as ApplicationMutationBinding<S>>::Input: Clone + Send + Sync,
        <A::Binding as ApplicationMutationBinding<S>>::Result: Serialize,
        <A::Binding as ApplicationMutationBinding<S>>::Denial: IntoHttpProblem,
        <A::Binding as ApplicationMutationBinding<S>>::IdempotencyKey:
            WorthQueryAutoIdempotencyKey + FromStr,
        <A::Binding as ApplicationMutationBinding<S>>::ScopeBinding:
            ApplicationMutationScopeResolution<
                S,
                <A::Binding as ApplicationMutationBinding<S>>::PrincipalIdentity,
            >,
    {
        self.push(
            method,
            path,
            RouteKind::Endpoint(Box::new(ActionEndpoint::<A, E>::new(extractor))),
        )
    }

    pub fn route_query<Q, E>(self, method: Method, path: &str, extractor: E) -> Self
    where
        P: HttpQueryRoute<Q>,
        Q: WorthQuerySessionQuery<S> + 'static,
        Q::Row: Serialize,
        E: HttpExtract<Q>,
    {
        self.push(
            method,
            path,
            RouteKind::Endpoint(Box::new(QueryEndpoint::<Q, E>::new(extractor))),
        )
    }

    /// Bind the exact verifier issued by Query before registering its route.
    pub fn with_inbound_verifier<I: 'static>(
        mut self,
        verifier: WorthQueryInboundVerifierHandle,
    ) -> Self
    where
        P: HttpInboundRoute<I>,
    {
        if self.inbound.insert(TypeId::of::<I>(), verifier).is_some() {
            self.error
                .get_or_insert(HttpRouteBuildError::DuplicateInboundVerifier);
        }
        self
    }

    pub fn route_inbound<I: 'static>(self, method: Method, path: &str) -> Self
    where
        P: HttpInboundRoute<I>,
    {
        self.route_inbound_with_responder::<I>(method, path, json_receipt)
    }

    /// Adapt an admitted Query receipt to an application protocol, such as a
    /// signed binary acknowledgement. Query owns verification and custody.
    pub fn route_inbound_with_responder<I: 'static>(
        mut self,
        method: Method,
        path: &str,
        responder: impl Fn(HttpInboundOutcome<'_>) -> Result<HttpResponse, ProblemDetails>
            + Send
            + Sync
            + 'static,
    ) -> Self
    where
        P: HttpInboundRoute<I>,
    {
        let Some(verifier) = self.inbound.get(&TypeId::of::<I>()).cloned() else {
            self.error
                .get_or_insert(HttpRouteBuildError::MissingInboundVerifier);
            return self;
        };
        self.push(
            method,
            path,
            RouteKind::Endpoint(Box::new(InboundEndpoint::new(verifier, responder))),
        )
    }

    pub fn mount_health_probes(self, liveness: &str, readiness: &str) -> Self {
        self.push(Method::GET, liveness, RouteKind::Liveness).push(
            Method::GET,
            readiness,
            RouteKind::Readiness,
        )
    }

    /// Let the last inbound route authenticate through its installed envelope verifier.
    pub fn allow_unauthenticated(mut self) -> Self {
        match self.routes.last_mut() {
            Some((_, route)) => match &route.kind {
                RouteKind::Endpoint(endpoint) if endpoint.verifies_envelope() => {
                    route.allow_anonymous = true;
                }
                RouteKind::Liveness | RouteKind::Readiness => route.allow_anonymous = true,
                _ => {
                    self.error
                        .get_or_insert(HttpRouteBuildError::SessionPrincipalRequired);
                }
            },
            None => {
                self.error
                    .get_or_insert(HttpRouteBuildError::MissingRouteForAnonymousOptIn);
            }
        }
        self
    }

    pub fn build(self) -> Result<WorthHttpRouter<S, P>, HttpRouteBuildError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut routes = Radix::default();
        for (method, route) in self.routes {
            let pattern = route.pattern.clone();
            if !valid_pattern(&pattern) {
                return Err(HttpRouteBuildError::InvalidPattern);
            }
            routes.insert(method, &pattern, Arc::new(route))?;
        }
        Ok(WorthHttpRouter { routes })
    }

    pub(crate) fn push(mut self, method: Method, path: &str, kind: RouteKind<S, P>) -> Self {
        self.routes.push((
            method,
            Route {
                pattern: path.to_owned(),
                allow_anonymous: false,
                kind,
            },
        ));
        self
    }
}
