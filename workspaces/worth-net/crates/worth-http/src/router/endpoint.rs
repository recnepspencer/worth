use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use http::Uri;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{
        admission::authenticated_principal::{
            WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
        },
        WorthQueryUserFacingRefusal,
    },
    Home, InstallableProgram, Session,
};

use super::HttpInput;
use crate::protocol::{HttpDisclosurePosture, HttpResponse, ProblemDetails, ProtocolHeaders};

pub(crate) enum RouteKind<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    Liveness,
    Readiness,
    Endpoint(Box<dyn Endpoint<S, P>>),
    Framed(Box<dyn super::HttpStreamRoute<P>>),
    BlobDownload(Box<dyn crate::downloads::DownloadEndpoint<S, P>>),
    StreamingRequest(Box<dyn super::StreamingRequestEndpoint<S, P>>),
    Sse(Box<dyn crate::realtime::SseEndpoint<S, P>>),
    Socket(crate::realtime::SocketRoute<P>),
}

pub(crate) struct Route<S: ApplicationSchema, P: InstallableProgram<Schema = S>> {
    pub(crate) pattern: String,
    pub(crate) allow_anonymous: bool,
    pub(crate) kind: RouteKind<S, P>,
}

pub(crate) trait Endpoint<S, P>: Send + Sync
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
{
    fn reads_body(&self) -> bool;

    fn verifies_envelope(&self) -> bool {
        false
    }

    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails>;

    fn execute(&self, call: EndpointCall<'_, S, P>) -> Result<HttpResponse, ProblemDetails>;
}

pub(crate) struct EndpointCall<'a, S, P: InstallableProgram<Schema = S>> {
    pub(crate) home: &'a Home<P>,
    pub(crate) principal: Option<&'a WorthQueryAuthenticatedExternalPrincipal<S>>,
    pub(crate) scope: &'a WorthQueryRequestScope,
    pub(crate) deadline: Instant,
    pub(crate) headers: &'a ProtocolHeaders,
    pub(crate) disclosure: HttpDisclosurePosture,
    pub(crate) uri: &'a Uri,
    pub(crate) body: &'a [u8],
    pub(crate) pattern: &'a str,
    pub(crate) opened_sessions: &'a AtomicU64,
}

impl<'a, S: ApplicationSchema, P: InstallableProgram<Schema = S>> EndpointCall<'a, S, P> {
    pub(crate) fn session(&self) -> Result<Session<'a, P>, ProblemDetails> {
        crate::auth::check_interruption(self.scope)?;
        let principal = self.principal.ok_or_else(ProblemDetails::unauthenticated)?;
        self.opened_sessions.fetch_add(1, Ordering::Relaxed);
        let mut session = self
            .home
            .session(principal)
            .with_deadline(Some(self.deadline))
            .with_cancellation(self.scope.cancellation().clone());
        if let Some(branch) = &self.headers.branch {
            let found = session
                .branches()
                .branch(branch)
                .map_err(|denial| {
                    ProblemDetails::from_summary(denial.user_summary(), self.disclosure)
                })?
                .ok_or_else(ProblemDetails::missing)?;
            session = session.on_branch(found.branch());
        }
        Ok(session)
    }

    pub(crate) fn input(&self) -> HttpInput<'_> {
        HttpInput {
            uri: self.uri,
            body: self.body,
            pattern: self.pattern,
        }
    }
}
