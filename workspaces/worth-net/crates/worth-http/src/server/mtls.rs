use std::sync::Arc;

use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    server::{VerifierBuilderError, WebPkiClientVerifier},
    version::TLS13,
    RootCertStore, ServerConfig,
};

use super::HttpTlsPolicy;

/// TLS 1.3 custody with a required WebPKI client certificate and HTTP/2.
#[derive(Clone)]
pub struct MtlsServerConfig(Arc<ServerConfig>);

impl MtlsServerConfig {
    pub fn new(
        client_roots: RootCertStore,
        server_chain: Vec<CertificateDer<'static>>,
        server_key: PrivateKeyDer<'static>,
    ) -> Result<Self, MtlsServerConfigError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier =
            WebPkiClientVerifier::builder_with_provider(client_roots.into(), provider.clone())
                .build()
                .map_err(MtlsServerConfigError::ClientVerifier)?;
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&TLS13])?
            .with_client_cert_verifier(verifier)
            .with_single_cert(server_chain, server_key)?;
        config.alpn_protocols = vec![b"h2".to_vec()];
        config.max_early_data_size = 0;
        config.send_tls13_tickets = 0;
        Ok(Self(config.into()))
    }

    pub(super) fn rustls_config(&self) -> &Arc<ServerConfig> {
        &self.0
    }
}

impl From<MtlsServerConfig> for HttpTlsPolicy {
    fn from(config: MtlsServerConfig) -> Self {
        Self::MutualTls13H2(config)
    }
}

#[derive(Debug)]
pub enum MtlsServerConfigError {
    ClientVerifier(VerifierBuilderError),
    Tls(rustls::Error),
}

impl From<rustls::Error> for MtlsServerConfigError {
    fn from(error: rustls::Error) -> Self {
        Self::Tls(error)
    }
}

impl std::fmt::Display for MtlsServerConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ClientVerifier(error) => write!(formatter, "client trust configuration: {error}"),
            Self::Tls(error) => write!(formatter, "TLS identity configuration: {error}"),
        }
    }
}

impl std::error::Error for MtlsServerConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ClientVerifier(error) => Some(error),
            Self::Tls(error) => Some(error),
        }
    }
}
