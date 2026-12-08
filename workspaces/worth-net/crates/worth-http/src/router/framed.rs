use std::convert::Infallible;

use bytes::Bytes;
use http_body::Body;
use http_body_util::{combinators::UnsyncBoxBody, BodyExt};
use worth_query_host::{InstallableProgram, Session};

use super::{HttpInput, RouteKind, WorthHttpRouterBuilder};
use crate::{protocol::ProblemDetails, server::HttpWorkLease};
use worth_query_decl::facade::application_schema::ApplicationSchema;

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouterBuilder<S, P> {
    /// Serve a framed RPC stream over the server's mTLS 1.3 HTTP/2 transport.
    pub fn route_stream(self, path: &str, route: impl HttpStreamRoute<P>) -> Self {
        self.push(http::Method::POST, path, RouteKind::Framed(Box::new(route)))
    }
}

/// A streaming route opens under the authenticated session and shared request
/// lease. Admission runs before the route decodes its bounded request body.
pub trait HttpStreamRoute<P: InstallableProgram>: Send + Sync + 'static {
    fn request_content_type(&self) -> &'static str;

    fn admit(&self, session: &Session<'_, P>) -> Result<(), ProblemDetails>;

    fn open(
        &self,
        session: Session<'_, P>,
        input: HttpInput<'_>,
        lease: HttpWorkLease,
    ) -> Result<HttpStreamResponse, ProblemDetails>;
}

pub struct HttpStreamResponse {
    pub(crate) content_type: &'static str,
    pub(crate) body: UnsyncBoxBody<Bytes, Infallible>,
}

impl HttpStreamResponse {
    pub fn new(
        content_type: &'static str,
        body: impl Body<Data = Bytes, Error = Infallible> + Send + 'static,
    ) -> Self {
        Self {
            content_type,
            body: body.boxed_unsync(),
        }
    }
}
