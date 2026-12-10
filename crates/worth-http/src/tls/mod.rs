//! TLS 1.3 only, HTTP/2 by ALPN, hybrid post-quantum key exchange
//! (`X25519MLKEM768`) preferred or required, and optional mutual TLS:
//! client certificates chain to the configured roots, and the verified
//! leaf's one SPIFFE URI SAN names the peer. The crypto provider is
//! aws-lc-rs.

mod spiffe;

use std::sync::Arc;

use rustls::crypto::aws_lc_rs::{default_provider, kx_group};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig};

pub(crate) use spiffe::spiffe_id;

use crate::error::Error;

/// Whether the server asks clients for a certificate.
#[derive(Clone)]
enum ClientAuth {
    None,
    /// Verified when presented; a peer without one authenticates by bearer
    /// token or not at all.
    Optional(Arc<RootCertStore>),
    Required(Arc<RootCertStore>),
}

/// Which key exchanges a TLS 1.3 handshake may settle on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PqTlsPolicy {
    /// `X25519MLKEM768` first; a peer offering no hybrid group falls back
    /// to X25519 or P-256.
    #[default]
    HybridPreferred,
    /// `X25519MLKEM768` only: a classical-only peer fails the handshake.
    PostQuantumRequired,
}

impl PqTlsPolicy {
    /// The aws-lc-rs provider with this policy's key-exchange groups, in
    /// preference order; build a client's `rustls::ClientConfig` on it to
    /// speak the same policy.
    pub fn crypto_provider(self) -> CryptoProvider {
        let mut provider = default_provider();
        provider.kx_groups = match self {
            Self::HybridPreferred => vec![
                kx_group::X25519MLKEM768,
                kx_group::X25519,
                kx_group::SECP256R1,
            ],
            Self::PostQuantumRequired => vec![kx_group::X25519MLKEM768],
        };
        provider
    }
}

/// The server's TLS 1.3 identity, key-exchange policy and
/// client-certificate policy.
#[derive(Clone)]
pub struct TlsConfig {
    chain: Vec<CertificateDer<'static>>,
    key: Arc<PrivateKeyDer<'static>>,
    clients: ClientAuth,
    policy: PqTlsPolicy,
}

fn pem_error(error: rustls::pki_types::pem::Error) -> Error {
    Error::Tls(Box::new(error))
}

impl TlsConfig {
    /// The server's certificate chain (leaf first) and private key, PEM.
    pub fn from_pem(chain: &[u8], key: &[u8]) -> Result<Self, Error> {
        let chain = CertificateDer::pem_slice_iter(chain)
            .collect::<Result<Vec<_>, _>>()
            .map_err(pem_error)?;
        if chain.is_empty() {
            return Err(Error::Config {
                why: "the certificate PEM holds no certificate",
            });
        }
        let key = PrivateKeyDer::from_pem_slice(key).map_err(pem_error)?;
        Ok(Self {
            chain,
            key: Arc::new(key),
            clients: ClientAuth::None,
            policy: PqTlsPolicy::default(),
        })
    }

    /// The key-exchange policy; [`PqTlsPolicy::HybridPreferred`] unless set.
    #[must_use]
    pub fn post_quantum(mut self, policy: PqTlsPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Verifies client certificates against the CA certificates in
    /// `roots` (PEM). With `required`, a peer without one is refused at the
    /// handshake; otherwise it may still authenticate by bearer token.
    pub fn verify_clients(mut self, roots: &[u8], required: bool) -> Result<Self, Error> {
        let mut store = RootCertStore::empty();
        for root in CertificateDer::pem_slice_iter(roots) {
            store.add(root.map_err(pem_error)?)?;
        }
        if store.is_empty() {
            return Err(Error::Config {
                why: "the client CA PEM holds no certificate",
            });
        }
        let store = Arc::new(store);
        self.clients = match required {
            true => ClientAuth::Required(store),
            false => ClientAuth::Optional(store),
        };
        Ok(self)
    }

    /// The rustls configuration: TLS 1.3 only, ALPN `h2` only, the
    /// policy's key-exchange groups.
    pub(crate) fn server_config(&self) -> Result<Arc<ServerConfig>, Error> {
        let provider = Arc::new(self.policy.crypto_provider());
        let builder = ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])?;
        let verifier = |roots: &Arc<RootCertStore>| {
            WebPkiClientVerifier::builder_with_provider(roots.clone(), provider.clone())
        };
        let builder = match &self.clients {
            ClientAuth::None => builder.with_no_client_auth(),
            ClientAuth::Optional(roots) => builder.with_client_cert_verifier(
                verifier(roots)
                    .allow_unauthenticated()
                    .build()
                    .map_err(|e| Error::Tls(Box::new(e)))?,
            ),
            ClientAuth::Required(roots) => builder.with_client_cert_verifier(
                verifier(roots)
                    .build()
                    .map_err(|e| Error::Tls(Box::new(e)))?,
            ),
        };
        let mut config = builder.with_single_cert(self.chain.clone(), self.key.clone_key())?;
        config.alpn_protocols = vec![b"h2".to_vec()];
        Ok(Arc::new(config))
    }
}
