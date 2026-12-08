use std::{sync::Arc, time::Instant};

use bytes::Bytes;
use http::{header, request::Parts, Request, StatusCode};
use hyper::body::Incoming;
use hyper::upgrade::OnUpgrade;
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
    protocol::{json, ProblemDetails, ProtocolHeaders},
    realtime::{StreamContext, StreamLease},
    router::{EndpointCall, HttpInput, Route, RouteKind},
};

use super::{
    admission::{AdmissionRefused, ConnectionLease, RequestLease},
    connection::PeerCertificates,
    media::MediaRequest,
    payload, streaming, wire, HttpTlsPolicy, Server, WireResponse,
};

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Server<S, P> {
    pub(super) async fn respond(
        self: &Arc<Self>,
        request: Request<Incoming>,
        certificates: Option<PeerCertificates>,
        connection: Arc<ConnectionLease>,
    ) -> WireResponse {
        let response = self.preflight(request, certificates, connection).await;
        response.unwrap_or_else(|problem| wire::fixed(problem.into_response()))
    }

    async fn preflight(
        self: &Arc<Self>,
        mut request: Request<Incoming>,
        certificates: Option<PeerCertificates>,
        connection: Arc<ConnectionLease>,
    ) -> Result<WireResponse, ProblemDetails> {
        let route = self.router.find(request.method(), request.uri().path());
        let live = matches!(route.map(|route| &route.kind), Some(RouteKind::Liveness));
        if !live && self.gate.is_draining() {
            return Err(ProblemDetails::draining());
        }
        let streamed_request = matches!(
            route.map(|route| &route.kind),
            Some(RouteKind::StreamingRequest(_))
        );
        payload::check_limits(&request, self.limits, !streamed_request)?;
        if live {
            return Ok(wire::fixed(json(StatusCode::OK, &"live")));
        }
        let route = route.ok_or_else(ProblemDetails::missing)?;
        if matches!(route.kind, RouteKind::Readiness) {
            return Ok(wire::fixed(json(StatusCode::OK, &"ready")));
        }
        let headers = ProtocolHeaders::parse(request.headers(), self.branches)?;
        let (reads_body, streaming, upgrade) = match &route.kind {
            RouteKind::Liveness | RouteKind::Readiness => unreachable!("probe already handled"),
            RouteKind::Endpoint(endpoint) => {
                endpoint.validate_headers(&headers)?;
                (endpoint.reads_body(), false, None)
            }
            RouteKind::Framed(framed) => {
                if !matches!(self.tls, HttpTlsPolicy::MutualTls13H2(_)) {
                    return Err(ProblemDetails::unauthenticated());
                }
                let values = request.headers().get_all(header::CONTENT_TYPE);
                let mut values = values.iter();
                if values.next().map(|value| value.as_bytes())
                    != Some(framed.request_content_type().as_bytes())
                    || values.next().is_some()
                {
                    return Err(ProblemDetails::bad_request());
                }
                (true, true, None)
            }
            RouteKind::BlobDownload(_) => (false, true, None),
            RouteKind::StreamingRequest(endpoint) => {
                endpoint.validate_headers(&headers)?;
                (false, false, None)
            }
            RouteKind::Sse(sse) => (sse.reads_body(), true, None),
            RouteKind::Socket(_) => (false, true, Some(hyper::upgrade::on(&mut request))),
        };
        if streaming && (headers.as_of.is_some() || headers.head.is_some() || headers.key.is_some())
        {
            return Err(ProblemDetails::bad_request());
        }
        let lease = self.gate.request().map_err(|denial| match denial {
            AdmissionRefused::Overloaded => ProblemDetails::overloaded(),
            AdmissionRefused::Draining => ProblemDetails::draining(),
        })?;
        let mut cancel = CancelOnDrop(Some(lease.cancellation.clone()));
        let deadline = Instant::now() + self.limits.request_timeout;
        let request = RequestDispatch {
            request,
            headers,
            deadline,
            route: route.clone(),
            reads_body,
            upgrade,
        };
        let lifetime = StreamLease {
            request: lease,
            _connection: connection,
            phase: self.gate.subscribe(),
        };
        let response = tokio::time::timeout_at(
            deadline.into(),
            self.dispatch(request, lifetime, certificates),
        )
        .await
        .map_err(|_| ProblemDetails::timeout())??;
        if streaming {
            cancel.0.take();
        }
        Ok(response)
    }

    async fn dispatch(
        self: &Arc<Self>,
        dispatch: RequestDispatch<S, P>,
        lease: StreamLease,
        certificates: Option<PeerCertificates>,
    ) -> Result<WireResponse, ProblemDetails> {
        let RequestDispatch {
            request,
            headers,
            deadline,
            route,
            reads_body,
            upgrade,
        } = dispatch;
        let (parts, body) = request.into_parts();
        let scope = WorthQueryRequestScope::new(
            Some(deadline),
            lease.request.cancellation.token(),
            self.home()
                .ok_or_else(ProblemDetails::draining)?
                .clock()
                .clone(),
        );
        let parts = Arc::new(parts);
        let principal = self
            .authenticate(
                parts.clone(),
                certificates,
                scope.clone(),
                lease.request.clone(),
            )
            .await?;
        if principal.is_none() && !route.allow_anonymous {
            return Err(ProblemDetails::unauthenticated());
        }
        if matches!(
            route.kind,
            RouteKind::BlobDownload(_) | RouteKind::StreamingRequest(_)
        ) {
            return MediaRequest {
                home: self.home().ok_or_else(ProblemDetails::draining)?,
                principal,
                scope,
                deadline,
                headers,
                disclosure: self.disclosure,
                parts,
                body,
                route,
                opened_sessions: self.opened_sessions.clone(),
                max_json_bytes: self.limits.max_json_body_bytes,
                lease,
            }
            .serve()
            .await;
        }
        let body = if reads_body {
            payload::bounded_body(body, self.limits.max_json_body_bytes).await?
        } else {
            Bytes::new()
        };
        let worker = if matches!(
            route.kind,
            RouteKind::Framed(_) | RouteKind::Sse(_) | RouteKind::Socket(_)
        ) {
            let mut owner = self.live_worker.lock().unwrap();
            if owner.is_none() {
                *owner = Some(
                    crate::realtime::LiveWorker::start().map_err(|_| ProblemDetails::internal())?,
                );
            }
            owner.clone()
        } else {
            None
        };
        let execution_worker = worker.clone();
        let inner = self.clone();
        let execute = move || {
            check_interruption(&scope)?;
            let home = inner.home().ok_or_else(ProblemDetails::draining)?;
            let call = EndpointCall {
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
            };
            if let RouteKind::Endpoint(endpoint) = &route.kind {
                let _lease = &lease;
                return endpoint.execute(call).map(wire::fixed);
            }
            if let RouteKind::Framed(framed) = &route.kind {
                let session = call.session()?;
                let branch = session.branch();
                let session = session.on_branch(branch);
                framed.admit(&session)?;
                let lease = streaming::HttpWorkLease::for_stream(
                    lease,
                    execution_worker.expect("framed RPC selected its live worker"),
                );
                let response = framed.open(session, call.input(), lease.clone())?;
                return Ok(wire::infallible(streaming::streaming(response, lease)));
            }
            let branch = call.session()?.branch();
            let context = StreamContext {
                home,
                principal: principal.ok_or_else(ProblemDetails::unauthenticated)?,
                branch,
                timeout: inner.limits.request_timeout,
                message_bytes: inner.limits.max_json_body_bytes.min(64 * 1024),
                worker: execution_worker.expect("stream admission selected its live worker"),
                opened_sessions: inner.opened_sessions.clone(),
                lease,
            };
            match &route.kind {
                RouteKind::Sse(sse) => sse.open(
                    context,
                    HttpInput {
                        body: &body,
                        uri: &parts.uri,
                        pattern: &route.pattern,
                    },
                    &parts.headers,
                    inner.disclosure,
                ),
                RouteKind::Socket(socket) => socket.open(
                    context,
                    &parts,
                    upgrade.expect("selected upgrade route"),
                    inner.disclosure,
                ),
                _ => unreachable!("selected streaming endpoint"),
            }
            .map(wire::infallible)
        };
        match worker {
            Some(worker) => worker
                .run(execute)
                .await
                .map_err(|_| ProblemDetails::internal())?,
            None => tokio::task::spawn_blocking(execute)
                .await
                .map_err(|_| ProblemDetails::internal())?,
        }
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

struct RequestDispatch<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    request: Request<Incoming>,
    headers: ProtocolHeaders,
    deadline: Instant,
    route: Arc<Route<S, P>>,
    reads_body: bool,
    upgrade: Option<OnUpgrade>,
}

struct CancelOnDrop(Option<WorthQueryCancellationSource>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if let Some(cancellation) = &self.0 {
            cancellation.cancel();
        }
    }
}
