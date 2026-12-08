mod adapter;
mod credentials;

use std::{future::Future, pin::Pin, time::SystemTime};

use http::{HeaderMap, Method};
use rustls::pki_types::CertificateDer;
use worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity;
use worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope;

pub use adapter::HttpAuthentication;
pub(crate) use adapter::{check_interruption, AdmittedHttpAuthentication, HttpVerifier};
pub use credentials::{Bearer, MtlsSpiffe};

/// Authenticator input consists solely of request metadata and the TLS peer.
pub struct HttpAuthParts<'request> {
    pub method: &'request Method,
    pub path: &'request str,
    pub headers: &'request HeaderMap,
    pub peer_tls_cert_chain: Option<&'request [CertificateDer<'static>]>,
}

pub enum HttpAuthOutcome {
    Principal {
        identity: WorthQueryExternalPrincipalIdentity,
        credential_expires_at: SystemTime,
    },
    Anonymous,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum HttpAuthRefusal {
    InvalidCredential,
    Unavailable,
    KmsUnavailable,
}

pub trait HttpAuthenticator<Schema>: Send + Sync + 'static {
    /// Stable identity for the verifier configuration used by Query admission.
    fn configuration_identity(&self) -> &str;
    fn authenticate(&self, parts: HttpAuthParts<'_>) -> Result<HttpAuthOutcome, HttpAuthRefusal>;
}

pub type HttpAuthFuture<'request> =
    Pin<Box<dyn Future<Output = Result<HttpAuthOutcome, HttpAuthRefusal>> + Send + 'request>>;

/// An asynchronous credential verifier. Only request metadata and the TLS peer
/// are available. The request scope carries the transport deadline and cancellation.
pub trait AsyncHttpAuthenticator<Schema>: Send + Sync + 'static {
    fn configuration_identity(&self) -> &str;

    fn authenticate<'request>(
        &'request self,
        parts: HttpAuthParts<'request>,
        scope: &'request WorthQueryRequestScope,
    ) -> HttpAuthFuture<'request>;
}
