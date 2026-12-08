use http::StatusCode;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::primary_graph::{WorthQueryInboundReceiptPosture, WorthQueryInboundVerifierHandle},
    InstallableProgram,
};

use super::endpoint::{Endpoint, EndpointCall};
use crate::protocol::{inbound_refusal, json, HttpResponse, ProblemDetails, ProtocolHeaders};

/// The program explicitly exposes this inbound source on HTTP.
pub trait HttpInboundRoute<Inbound>: InstallableProgram {}

pub(super) struct InboundEndpoint(pub(super) WorthQueryInboundVerifierHandle);

impl<S, P> Endpoint<S, P> for InboundEndpoint
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
{
    fn reads_body(&self) -> bool {
        true
    }

    fn verifies_envelope(&self) -> bool {
        true
    }

    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails> {
        if headers.key.is_some()
            || headers.head.is_some()
            || headers.branch.is_some()
            || headers.as_of.is_some()
        {
            return Err(ProblemDetails::bad_request());
        }
        Ok(())
    }

    fn execute(&self, call: EndpointCall<'_, S, P>) -> Result<HttpResponse, ProblemDetails> {
        use WorthQueryInboundReceiptPosture as Posture;
        let receipt = call
            .home
            .inbound()
            .receive(&self.0, call.body, call.scope)
            .execute()
            .map_err(|denial| inbound_refusal(denial, call.disclosure))?;
        let (status, posture) = match receipt.posture() {
            Posture::AcceptedPending => (StatusCode::ACCEPTED, "accepted-pending"),
            Posture::AlreadyAccepted => (StatusCode::ACCEPTED, "already-accepted"),
            Posture::Performed => (StatusCode::OK, "performed"),
            Posture::AlreadyCompleted => (StatusCode::OK, "already-completed"),
            Posture::Rejected => return Err(ProblemDetails::domain_denied()),
        };
        Ok(json(
            status,
            &serde_json::json!({
                "posture": posture,
                "message_identity": receipt.message_identity(),
                "envelope_digest": receipt.envelope_digest(),
            }),
        ))
    }
}
