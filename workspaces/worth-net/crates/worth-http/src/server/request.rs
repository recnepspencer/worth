use std::{sync::Arc, time::Instant};

use bytes::Bytes;
use http::{request::Parts, Request, StatusCode};
use hyper::body::Incoming;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::admission::authenticated_principal::{
        WorthQueryAuthenticatedExternalPrincipal, WorthQueryCancellationSource,
        WorthQueryRequestScope,
    },
    InstallableProgram,
};

use crate::{
    auth::{check_interruption, HttpAuthParts},
    protocol::{json, HttpResponse, ProblemDetails, ProtocolHeaders},
    router::{EndpointCall, Route, RouteKind},
};

use super::{
    admission::{AdmissionRefused, RequestLease},
    connection::PeerCertificates,
    payload, Server,
};

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Server<S, P> {
    pub(super) async fn respond(
        self: &Arc<Self>,
        request: Request<Incoming>,
        certificates: Option<PeerCertificates>,
    ) -> HttpResponse {
        let response = self.preflight(request, certificates).await;
        response.unwrap_or_else(ProblemDetails::into_response)
    }

    async fn preflight(
        self: &Arc<Self>,
        request: Request<Incoming>,
        certificates: Option<PeerCertificates>,
    ) -> Result<HttpResponse, ProblemDetails> {
        let route = self.router.find(request.method(), request.uri().path());
        let live = matches!(route.map(|route| &route.kind), Some(RouteKind::Liveness));
        if !live && self.gate.is_draining() {
            return Err(ProblemDetails::draining());
        }
        payload::check_limits(&request, self.limits)?;
        if live {
            return Ok(json(StatusCode::OK, &"live"));
        }
        let route = route.ok_or_else(ProblemDetails::missing)?;
        let RouteKind::Endpoint(endpoint) = &route.kind else {
            return Ok(json(StatusCode::OK, &"ready"));
        };

        let headers = ProtocolHeaders::parse(request.headers(), self.branches)?;
        endpoint.validate_headers(&headers)?;
        let lease = self.gate.request().map_err(|denial| match denial {
            AdmissionRefused::Overloaded => ProblemDetails::overloaded(),
            AdmissionRefused::Draining => ProblemDetails::draining(),
        })?;
        let _cancel = CancelOnDrop(lease.cancellation.clone());
        let deadline = Instant::now() + self.limits.request_timeout;
        let request = RequestDispatch {
            request,
            headers,
            deadline,
            route: route.clone(),
            reads_body: endpoint.reads_body(),
        };
        tokio::time::timeout_at(deadline.into(), self.dispatch(request, lease, certificates))
            .await
            .map_err(|_| ProblemDetails::timeout())?
    }

    async fn dispatch(
        self: &Arc<Self>,
        dispatch: RequestDispatch<S, P>,
        lease: Arc<RequestLease>,
        certificates: Option<PeerCertificates>,
    ) -> Result<HttpResponse, ProblemDetails> {
        let RequestDispatch {
            request,
            headers,
            deadline,
            route,
            reads_body,
        } = dispatch;
        let (parts, body) = request.into_parts();
        let scope = WorthQueryRequestScope::new(
            Some(deadline),
            lease.cancellation.token(),
            self.home()
                .ok_or_else(ProblemDetails::draining)?
                .clock()
                .clone(),
        );
        let parts = Arc::new(parts);
        let principal = self
            .authenticate(parts.clone(), certificates, scope.clone(), lease.clone())
            .await?;
        if principal.is_none() && !route.allow_anonymous {
            return Err(ProblemDetails::unauthenticated());
        }
        let body = if reads_body {
            payload::bounded_body(body, self.limits.max_json_body_bytes).await?
        } else {
            Bytes::new()
        };
        let inner = self.clone();
        tokio::task::spawn_blocking(move || {
            let _lease = lease;
            check_interruption(&scope)?;
            let RouteKind::Endpoint(endpoint) = &route.kind else {
                unreachable!("selected endpoint")
            };
            let home = inner.home().ok_or_else(ProblemDetails::draining)?;
            endpoint.execute(EndpointCall {
                home: &home,
                principal: principal.as_ref(),
                scope: &scope,
                deadline,
                headers: &headers,
                disclosure: inner.disclosure,
                uri: &parts.uri,
                body: &body,
                pattern: &route.pattern,
                opened_sessions: &inner.opened_sessions,
            })
        })
        .await
        .map_err(|_| ProblemDetails::internal())?
    }

    async fn authenticate(
        self: &Arc<Self>,
        parts: Arc<Parts>,
        certificates: Option<PeerCertificates>,
        scope: WorthQueryRequestScope,
        lease: Arc<RequestLease>,
    ) -> Result<Option<WorthQueryAuthenticatedExternalPrincipal<S>>, ProblemDetails> {
        if self.auth.is_none() {
            return Ok(None);
        }
        let inner = self.clone();
        tokio::task::spawn_blocking(move || {
            let _lease = lease;
            let auth = inner.auth.as_ref().expect("configured authentication");
            auth.authenticate(
                HttpAuthParts {
                    method: &parts.method,
                    path: parts.uri.path(),
                    headers: &parts.headers,
                    peer_tls_cert_chain: certificates.as_deref(),
                },
                &scope,
            )
        })
        .await
        .map_err(|_| ProblemDetails::internal())?
    }
}

struct RequestDispatch<S, P> {
    request: Request<Incoming>,
    headers: ProtocolHeaders,
    deadline: Instant,
    route: Arc<Route<S, P>>,
    reads_body: bool,
}

struct CancelOnDrop(WorthQueryCancellationSource);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}
