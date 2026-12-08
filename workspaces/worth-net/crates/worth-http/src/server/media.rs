use std::{
    sync::{atomic::AtomicU64, Arc},
    time::Instant,
};

use http::request::Parts;
use hyper::body::Incoming;
use tokio::sync::oneshot;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::admission::authenticated_principal::{
        WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
    },
    Home, InstallableProgram,
};

use crate::{
    protocol::{HttpDisclosurePosture, ProblemDetails, ProtocolHeaders},
    realtime::StreamLease,
    router::{EndpointCall, IncomingBody, Route, RouteKind},
};

use super::{wire, WireResponse};

pub(super) struct MediaRequest<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    pub(super) home: Arc<Home<P>>,
    pub(super) principal: Option<WorthQueryAuthenticatedExternalPrincipal<S>>,
    pub(super) scope: WorthQueryRequestScope,
    pub(super) deadline: Instant,
    pub(super) headers: ProtocolHeaders,
    pub(super) disclosure: HttpDisclosurePosture,
    pub(super) parts: Arc<Parts>,
    pub(super) body: Incoming,
    pub(super) route: Arc<Route<S, P>>,
    pub(super) opened_sessions: Arc<AtomicU64>,
    pub(super) max_json_bytes: usize,
    pub(super) lease: StreamLease,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> MediaRequest<S, P> {
    pub(super) async fn serve(self) -> Result<WireResponse, ProblemDetails> {
        let (mut reply, response) = oneshot::channel();
        let runtime = tokio::runtime::Handle::current();
        // A slow peer can hold a Store reader or writer across frames.
        // Request admission bounds these workers independently of the
        // shared blocking pool used for short requests and authentication.
        std::thread::Builder::new()
            .name("worth-http-blob".into())
            .spawn(move || {
                let _runtime = runtime.enter();
                let call = EndpointCall {
                    home: &self.home,
                    principal: self.principal.as_ref(),
                    scope: &self.scope,
                    deadline: self.deadline,
                    headers: &self.headers,
                    disclosure: self.disclosure,
                    uri: &self.parts.uri,
                    body: &[],
                    pattern: &self.route.pattern,
                    opened_sessions: &self.opened_sessions,
                };
                match &self.route.kind {
                    RouteKind::BlobDownload(endpoint) => {
                        drop(self.body);
                        endpoint.serve(call, &self.parts.headers, reply);
                    }
                    RouteKind::StreamingRequest(endpoint) => {
                        let result = endpoint.execute(
                            call,
                            &self.parts.headers,
                            IncomingBody::new(self.body, &mut reply),
                            self.max_json_bytes,
                        );
                        let _ = reply.send(result.map(wire::fixed));
                    }
                    _ => unreachable!("selected blob route"),
                }
                drop(self.home);
                drop(self.lease);
            })
            .map_err(|_| ProblemDetails::overloaded())?;
        response.await.map_err(|_| ProblemDetails::internal())?
    }
}
