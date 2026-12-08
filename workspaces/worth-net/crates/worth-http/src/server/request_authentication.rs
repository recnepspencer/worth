//! Verify request metadata while holding the original transport admission lease.

use std::sync::Arc;

use http::request::Parts;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::admission::authenticated_principal::{
        WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
    },
    InstallableProgram,
};

use crate::{
    auth::{check_interruption, HttpAuthParts, HttpVerifier},
    protocol::ProblemDetails,
};

use super::{connection::PeerCertificates, RequestLease, Server};

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> Server<S, P> {
    pub(super) async fn authenticate(
        self: &Arc<Self>,
        parts: Arc<Parts>,
        certificates: Option<PeerCertificates>,
        scope: WorthQueryRequestScope,
        lease: Arc<RequestLease>,
    ) -> Result<Option<WorthQueryAuthenticatedExternalPrincipal<S>>, ProblemDetails> {
        let Some(auth) = &self.auth else {
            return Ok(None);
        };
        check_interruption(&scope)?;
        match auth.verifier() {
            HttpVerifier::Asynchronous(verifier) => {
                let outcome = tokio::select! {
                    biased;
                    _ = scope.cancellation().cancelled() => return Err(ProblemDetails::cancelled()),
                    outcome = verifier.authenticate(metadata(&parts, &certificates), &scope) => outcome,
                };
                auth.finish_verification(outcome, &scope)
            }
            HttpVerifier::Synchronous(verifier) => {
                let verifier = Arc::clone(verifier);
                let server = self.clone();
                tokio::task::spawn_blocking(move || {
                    let _lease = lease;
                    check_interruption(&scope)?;
                    let auth = server.auth.as_ref().expect("configured authentication");
                    let outcome = verifier.authenticate(metadata(&parts, &certificates));
                    auth.finish_verification(outcome, &scope)
                })
                .await
                .map_err(|_| ProblemDetails::internal())?
            }
        }
    }
}

fn metadata<'request>(
    parts: &'request Parts,
    certificates: &'request Option<PeerCertificates>,
) -> HttpAuthParts<'request> {
    HttpAuthParts {
        method: &parts.method,
        path: parts.uri.path(),
        headers: &parts.headers,
        peer_tls_cert_chain: certificates.as_deref(),
    }
}
