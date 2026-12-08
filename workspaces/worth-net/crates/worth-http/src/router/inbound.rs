use http::StatusCode;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::primary_graph::{
        WorthQueryInboundAdmissionDenial, WorthQueryInboundAuthenticatedPermanentDenial,
        WorthQueryInboundReceipt, WorthQueryInboundReceiptPosture, WorthQueryInboundVerifierHandle,
    },
    InstallableProgram,
};

use super::endpoint::{Endpoint, EndpointCall};
use crate::protocol::{
    inbound_refusal, json, HttpDisclosurePosture, HttpResponse, ProblemDetails, ProtocolHeaders,
};

/// The program explicitly exposes this inbound source on HTTP.
pub trait HttpInboundRoute<Inbound>: InstallableProgram {}

/// A Query-issued result bound to the verified envelope. Verification and
/// other refusals without this proof use the server's disclosure policy.
pub enum HttpInboundOutcome<'receipt> {
    Receipt(&'receipt WorthQueryInboundReceipt),
    PermanentDenial(&'receipt WorthQueryInboundAuthenticatedPermanentDenial),
}

type Responder =
    dyn Fn(HttpInboundOutcome<'_>) -> Result<HttpResponse, ProblemDetails> + Send + Sync;

pub(super) struct InboundEndpoint {
    verifier: WorthQueryInboundVerifierHandle,
    responder: Box<Responder>,
}

impl InboundEndpoint {
    pub(super) fn new(
        verifier: WorthQueryInboundVerifierHandle,
        responder: impl Fn(HttpInboundOutcome<'_>) -> Result<HttpResponse, ProblemDetails>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            verifier,
            responder: Box::new(responder),
        }
    }
}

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
        let outcome = call
            .home
            .inbound()
            .receive(&self.verifier, call.body, call.scope)
            .execute();
        respond(outcome, call.disclosure, &*self.responder)
    }
}

fn respond(
    outcome: Result<WorthQueryInboundReceipt, WorthQueryInboundAdmissionDenial>,
    disclosure: HttpDisclosurePosture,
    responder: &Responder,
) -> Result<HttpResponse, ProblemDetails> {
    match outcome {
        Ok(receipt) => responder(HttpInboundOutcome::Receipt(&receipt)),
        Err(WorthQueryInboundAdmissionDenial::AuthenticatedPermanent(denial)) => {
            responder(HttpInboundOutcome::PermanentDenial(&denial))
        }
        Err(denial) => Err(inbound_refusal(denial, disclosure)),
    }
}

pub(super) fn json_receipt(
    outcome: HttpInboundOutcome<'_>,
) -> Result<HttpResponse, ProblemDetails> {
    use WorthQueryInboundReceiptPosture as Posture;
    let HttpInboundOutcome::Receipt(receipt) = outcome else {
        return Err(ProblemDetails::domain_denied());
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use worth_query_host::facade::primary_graph::WorthQueryInboundVerificationDenial;

    #[test]
    fn signing_is_unreachable_for_receives_without_authenticated_custody() {
        use WorthQueryInboundAdmissionDenial as Denial;

        for (disclosure, invalid_credential_status) in [
            (HttpDisclosurePosture::HideExistence, StatusCode::NOT_FOUND),
            (HttpDisclosurePosture::RevealDenials, StatusCode::FORBIDDEN),
        ] {
            let cases = [
                (
                    Denial::Verification(WorthQueryInboundVerificationDenial::AuthenticationFailed),
                    invalid_credential_status,
                ),
                (Denial::UnknownCorrelation, StatusCode::NOT_FOUND),
            ];
            for (denial, expected) in cases {
                let problem = respond(Err(denial), disclosure, &|_| {
                    panic!("an outcome without authenticated custody cannot be signed")
                })
                .unwrap_err();
                assert_eq!(problem.status(), expected);
            }
        }
    }
}
