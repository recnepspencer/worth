use bytes::Bytes;
use http::HeaderMap;
use http_body_util::BodyExt;
use hyper::body::Incoming;
use tokio::{runtime::Handle, sync::oneshot};
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::InstallableProgram;

use super::EndpointCall;
use crate::{
    protocol::{HttpResponse, ProblemDetails, ProtocolHeaders},
    server::WireResponse,
};

pub(crate) trait StreamingRequestEndpoint<S: ApplicationSchema, P: InstallableProgram<Schema = S>>:
    Send + Sync
{
    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails>;

    fn execute(
        &self,
        call: EndpointCall<'_, S, P>,
        headers: &HeaderMap,
        body: IncomingBody<'_>,
        max_json_bytes: usize,
    ) -> Result<HttpResponse, ProblemDetails>;
}

pub(crate) struct IncomingBody<'a> {
    body: Incoming,
    reply: &'a mut oneshot::Sender<Result<WireResponse, ProblemDetails>>,
    runtime: Handle,
}

impl<'a> IncomingBody<'a> {
    pub(crate) fn new(
        body: Incoming,
        reply: &'a mut oneshot::Sender<Result<WireResponse, ProblemDetails>>,
    ) -> Self {
        Self {
            body,
            reply,
            runtime: Handle::current(),
        }
    }

    pub(crate) fn next(&mut self) -> Result<Option<Bytes>, ProblemDetails> {
        self.runtime.block_on(async {
            loop {
                let frame = tokio::select! {
                    biased;
                    _ = self.reply.closed() => return Err(ProblemDetails::cancelled()),
                    frame = self.body.frame() => frame,
                };
                let Some(frame) = frame else {
                    return Ok(None);
                };
                if let Ok(data) = frame
                    .map_err(|_| ProblemDetails::bad_request())?
                    .into_data()
                    && !data.is_empty()
                {
                    return Ok(Some(data));
                }
            }
        })
    }
}
