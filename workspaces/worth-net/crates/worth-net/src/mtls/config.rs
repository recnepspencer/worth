use std::sync::Arc;

use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    version::TLS13,
    ClientConfig, RootCertStore,
};

pub struct MtlsClientConfig(Arc<ClientConfig>);

impl MtlsClientConfig {
    pub fn new(
        server_roots: RootCertStore,
        client_chain: Vec<CertificateDer<'static>>,
        client_key: PrivateKeyDer<'static>,
    ) -> Result<Self, MtlsConfigError> {
        if server_roots.is_empty() {
            return Err(MtlsConfigError::MissingServerRoots);
        }
        let mut config =
            ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                .with_protocol_versions(&[&TLS13])?
                .with_root_certificates(server_roots)
                .with_client_auth_cert(client_chain, client_key)?;
        config.alpn_protocols = vec![b"h2".to_vec()];
        config.resumption = rustls::client::Resumption::disabled();
        Ok(Self(config.into()))
    }

    pub fn into_rustls(self) -> Arc<ClientConfig> {
        self.0
    }
}

#[derive(Debug)]
pub enum MtlsConfigError {
    MissingServerRoots,
    Tls(rustls::Error),
}

impl From<rustls::Error> for MtlsConfigError {
    fn from(error: rustls::Error) -> Self {
        Self::Tls(error)
    }
}

impl std::fmt::Display for MtlsConfigError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingServerRoots => formatter.write_str("no trusted server roots configured"),
            Self::Tls(error) => write!(formatter, "TLS identity configuration: {error}"),
        }
    }
}

impl std::error::Error for MtlsConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::MissingServerRoots => None,
            Self::Tls(error) => Some(error),
        }
    }
}
