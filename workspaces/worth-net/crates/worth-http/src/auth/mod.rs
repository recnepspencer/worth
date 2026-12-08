mod adapter;
mod credentials;

use std::time::SystemTime;

use http::{HeaderMap, Method};
use rustls::pki_types::CertificateDer;
use worth_query_decl::facade::authentication::WorthQueryExternalPrincipalIdentity;

pub use adapter::HttpAuthentication;
pub(crate) use adapter::{check_interruption, AdmittedHttpAuthentication};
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
