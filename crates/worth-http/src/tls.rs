//! Unbuffered TLS 1.3. Only incomplete records and unflushed ciphertext
//! survive a step. All encryption, record parsing and key updates are rustls's.
use crate::Error;
use rustls::crypto::{aws_lc_rs, CryptoProvider};
use rustls::{
    client::UnbufferedClientConnection, server::UnbufferedServerConnection,
    unbuffered::ConnectionState,
};
#[cfg(feature = "http")]
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer},
    ServerConfig,
};
use std::sync::Arc;
use zeroize::{Zeroize, Zeroizing};
#[cfg(feature = "http")]
pub(crate) type Tls = RecordLayer<UnbufferedServerConnection>;

/// The one post-quantum TLS profile: X25519MLKEM768 key exchange with
/// AES-256-GCM, and nothing to fall back to.
pub fn post_quantum_provider() -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        cipher_suites: vec![aws_lc_rs::cipher_suite::TLS13_AES_256_GCM_SHA384],
        kx_groups: vec![aws_lc_rs::kx_group::X25519MLKEM768],
        ..aws_lc_rs::default_provider()
    })
}

#[cfg(feature = "http")]
#[derive(Clone)]
pub struct TlsConfig(Arc<ServerConfig>);

#[cfg(feature = "http")]
impl TlsConfig {
    /// Prefers post-quantum key exchange, and still serves clients without it.
    pub fn new(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, Error> {
        Self::with_provider(Arc::new(aws_lc_rs::default_provider()), chain, key)
    }

    /// Refuses the handshake of a client that cannot do
    /// [`post_quantum_provider`]'s key exchange.
    pub fn post_quantum_only(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, Error> {
        Self::with_provider(post_quantum_provider(), chain, key)
    }

    fn with_provider(
        provider: Arc<CryptoProvider>,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
    ) -> Result<Self, Error> {
        let mut config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| Error::Configuration)?
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .map_err(|_| Error::Configuration)?;
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        config.send_tls13_tickets = 0;
        Ok(Self(Arc::new(config)))
    }

    pub(crate) fn open(&self) -> Result<Tls, Error> {
        let state =
            UnbufferedServerConnection::new(self.0.clone()).map_err(|_| Error::Configuration)?;
        Ok(RecordLayer::new(state))
    }
}

/// Both directions share the same bounded unbuffered record pump.
pub struct RecordLayer<S> {
    state: S,
    incoming: Zeroizing<Vec<u8>>,
    pub(crate) pending: Vec<u8>,
    pub(crate) ready: bool,
}

impl<S> RecordLayer<S> {
    pub fn new(state: S) -> Self {
        Self {
            state,
            incoming: Zeroizing::default(),
            pending: Vec::new(),
            ready: false,
        }
    }
    /// Transfer a completed unbuffered handshake, preserving any
    /// partial incoming record and unflushed handshake flight.
    pub fn into_parts(self) -> (S, Zeroizing<Vec<u8>>, Vec<u8>) {
        (self.state, self.incoming, self.pending)
    }
    pub fn state(&self) -> &S {
        &self.state
    }
    pub fn ready(&self) -> bool {
        self.ready
    }
    pub fn pending(&self) -> &[u8] {
        &self.pending
    }
    pub fn advance(&mut self, n: usize) -> Result<(), Error> {
        if n > self.pending.len() {
            return Err(Error::Transport);
        }
        self.pending.drain(..n);
        if self.pending.is_empty() {
            self.pending = Vec::new();
        }
        Ok(())
    }
    pub fn partial(&self) -> bool {
        !self.incoming.is_empty()
    }
}

// rustls exposes process_tls_records separately for its two concrete roles.
macro_rules! pump {
    ($role:ty) => {
        impl RecordLayer<$role> {
            pub fn receive(
                &mut self,
                data: &[u8],
                scratch: &mut [u8],
            ) -> Result<Zeroizing<Vec<u8>>, Error> {
                let mut plain = Zeroizing::default();
                self.receive_into(data, scratch, &mut plain)?;
                Ok(plain)
            }

            pub(crate) fn receive_into(
                &mut self,
                data: &[u8],
                scratch: &mut [u8],
                plain: &mut Zeroizing<Vec<u8>>,
            ) -> Result<(), Error> {
                if self.incoming.len().saturating_add(data.len()) > 128 * 1024 {
                    return Err(Error::TooLarge);
                }
                self.incoming.extend_from_slice(data);
                let available = self.incoming.len();
                let mut first = true;
                loop {
                    let status = self.state.process_tls_records(&mut self.incoming);
                    let mut discard = status.discard;
                    let mut blocked = false;
                    match status.state.map_err(|_| Error::Transport)? {
                        ConnectionState::EncodeTlsData(mut record) => {
                            let n = record.encode(scratch).map_err(|_| Error::Transport)?;
                            self.pending
                                .extend_from_slice(scratch.get(..n).ok_or(Error::Transport)?);
                        }
                        ConnectionState::TransmitTlsData(tx) => tx.done(),
                        ConnectionState::BlockedHandshake => blocked = true,
                        ConnectionState::ReadTraffic(mut records) => {
                            if first {
                                first = false;
                                // Unbuffered rustls decrypts in place. Keep plaintext in wiped
                                // owners, including the tail deferred behind a pipelined response.
                                if plain.capacity() - plain.len() < available {
                                    let mut next =
                                        Zeroizing::new(Vec::with_capacity(plain.len() + available));
                                    next.extend_from_slice(plain);
                                    *plain = next;
                                }
                            }
                            while let Some(record) = records.next_record() {
                                let record = record.map_err(|_| Error::Transport)?;
                                discard += record.discard;
                                plain.extend_from_slice(record.payload);
                            }
                        }
                        ConnectionState::WriteTraffic(_) => {
                            self.ready = true;
                            blocked = true;
                        }
                        ConnectionState::PeerClosed
                        | ConnectionState::Closed
                        | ConnectionState::ReadEarlyData(_) => return Err(Error::Transport),
                        _ => return Err(Error::Transport),
                    }
                    self.incoming
                        .get_mut(..discard)
                        .ok_or(Error::Transport)?
                        .zeroize();
                    self.incoming.drain(..discard);
                    if blocked {
                        break;
                    }
                }
                if self.incoming.is_empty() {
                    self.incoming = Zeroizing::default();
                }
                Ok(())
            }

            pub fn encrypt(&mut self, plain: &[u8], scratch: &mut [u8]) -> Result<(), Error> {
                let status = self.state.process_tls_records(&mut []);
                let ConnectionState::WriteTraffic(mut writer) =
                    status.state.map_err(|_| Error::Transport)?
                else {
                    return Err(Error::Transport);
                };
                let n = writer
                    .encrypt(plain, scratch)
                    .map_err(|_| Error::Transport)?;
                self.pending
                    .extend_from_slice(scratch.get(..n).ok_or(Error::Transport)?);
                Ok(())
            }
        }
    };
}
pump!(UnbufferedServerConnection);
pump!(UnbufferedClientConnection);

impl RecordLayer<UnbufferedClientConnection> {
    /// Request a reciprocal TLS 1.3 traffic key update.
    pub fn refresh_traffic_keys(&mut self) -> Result<(), Error> {
        let status = self.state.process_tls_records(&mut []);
        let ConnectionState::WriteTraffic(writer) = status.state.map_err(|_| Error::Transport)?
        else {
            return Err(Error::Transport);
        };
        writer.refresh_traffic_keys().map_err(|_| Error::Transport)
    }
}
