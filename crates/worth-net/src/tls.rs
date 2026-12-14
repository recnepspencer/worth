mod parked;
use crate::Error;
pub(crate) use parked::Channel;
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    server::WebPkiClientVerifier,
    ClientConfig, RootCertStore, ServerConfig,
};
use std::sync::Arc;
use worth_http::post_quantum_provider;

pub(crate) const ALPN: &[u8] = b"worth/1";

pub struct Identity {
    pub(crate) chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    roots: RootCertStore,
}

impl Identity {
    /// Supply this endpoint's chain and key, and trust anchors for its peer.
    pub fn new(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
        roots: RootCertStore,
    ) -> Self {
        Self { chain, key, roots }
    }
    pub(crate) fn server(self) -> Result<Arc<ServerConfig>, Error> {
        let provider = post_quantum_provider();
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(self.roots), provider.clone())
                .build()
                .map_err(|_| Error::Configuration)?;
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| Error::Configuration)?
            .with_client_cert_verifier(verifier)
            .with_single_cert(self.chain, self.key)
            .map_err(|_| Error::Configuration)?;
        config.enable_secret_extraction = true;
        config.send_tls13_tickets = 0;
        config.alpn_protocols = vec![ALPN.to_vec()];
        Ok(Arc::new(config))
    }
    pub(crate) fn client(self) -> Result<Arc<ClientConfig>, Error> {
        let mut config = ClientConfig::builder_with_provider(post_quantum_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| Error::Configuration)?
            .with_root_certificates(self.roots)
            .with_client_auth_cert(self.chain, self.key)
            .map_err(|_| Error::Configuration)?;
        config.resumption = rustls::client::Resumption::disabled();
        config.alpn_protocols = vec![ALPN.to_vec()];
        Ok(Arc::new(config))
    }
}
