//! After client authentication, rustls' kernel API keeps the TLS key
//! schedule. Instantiate its negotiated AWS-LC record cipher only while
//! processing a record. No native cipher contexts survive a parked step.
//! Records decrypt in place, so every buffer that held plaintext is zeroed
//! before it is released.
use crate::{lease, wire, Error, MAX_FRAME_BYTES};
use rustls::{
    crypto::cipher::{AeadKey, InboundOpaqueMessage, Iv, OutboundChunks, OutboundPlainMessage},
    kernel::KernelConnection,
    server::{ServerConnectionData, UnbufferedServerConnection},
    ConnectionTrafficSecrets, ContentType, ExtractedSecrets, ProtocolVersion, ServerConfig,
    Tls13CipherSuite,
};
use std::{io::Write, sync::Arc};
use worth_http::RecordLayer;
use zeroize::{Zeroize, Zeroizing};

type Handshake = RecordLayer<UnbufferedServerConnection>;
pub(crate) struct Channel {
    handshake: Option<Box<Handshake>>,
    active: Option<Box<Traffic>>,
    incoming: Vec<u8>,
    pending: Vec<u8>,
}
struct Traffic {
    kernel: KernelConnection<ServerConnectionData>,
    records: ExtractedSecrets,
    suite: &'static Tls13CipherSuite,
    identity: VerifiedPeer,
}
pub(crate) struct VerifiedPeer {
    pub directory: Box<[u8]>,
    pub fingerprint: [u8; 32],
}
impl Channel {
    pub fn new(tls: Arc<ServerConfig>) -> Result<Self, Error> {
        let conn = UnbufferedServerConnection::new(tls).map_err(|_| Error::Configuration)?;
        Ok(Self {
            handshake: Some(Box::new(RecordLayer::new(conn))),
            active: None,
            incoming: Vec::new(),
            pending: Vec::new(),
        })
    }
    pub fn ready(&self) -> bool {
        self.active.is_some()
    }
    pub fn identity(&self) -> Result<&VerifiedPeer, Error> {
        self.active
            .as_ref()
            .map(|a| &a.identity)
            .ok_or(Error::Unauthorized)
    }
    pub(crate) fn receive(
        &mut self,
        data: &[u8],
        scratch: &mut [u8],
        map: impl FnOnce(&[u8]) -> Option<Vec<u8>>,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        self.incoming.extend_from_slice(data);
        // Feed exactly one record at a time until Finished. The next record
        // may already request a reciprocal update under the application keys.
        while let Some(tls) = self.handshake.as_mut() {
            let [_, _, _, hi, lo, ..] = self.incoming.as_slice() else {
                return Ok(Zeroizing::new(Vec::new()));
            };
            let size = 5 + usize::from(u16::from_be_bytes([*hi, *lo]));
            if size > MAX_FRAME_BYTES + 261 {
                return Err(Error::Transport);
            }
            let Some(record) = self.incoming.get(..size) else {
                return Ok(Zeroizing::new(Vec::new()));
            };
            if !tls.receive(record, scratch)?.is_empty() {
                return Err(Error::Transport);
            }
            self.incoming.drain(..size);
            if tls.ready() {
                self.establish(map)?;
                break;
            }
        }
        let active = self.active.as_mut().ok_or(Error::Transport)?;
        let mut plain = Zeroizing::new(Vec::new());
        let mut rest = self.incoming.as_mut_slice();
        while let [typ, major, minor, hi, lo, ..] = &*rest {
            let n = usize::from(u16::from_be_bytes([*hi, *lo]));
            if (*typ, *major, *minor) != (23, 3, 3) || !(17..=MAX_FRAME_BYTES + 256).contains(&n) {
                return Err(Error::Transport);
            }
            if rest.len() < 5 + n {
                break;
            }
            let (_, body) = rest.split_at_mut(5);
            let (payload, tail) = body.split_at_mut(n);
            active.receive(payload, &mut plain, &mut self.pending)?;
            rest = tail;
        }
        let rest = rest.to_vec();
        self.incoming.zeroize();
        self.incoming = rest;
        Ok(plain)
    }
    fn establish(&mut self, map: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Result<(), Error> {
        let tls = self.handshake.take().ok_or(Error::Transport)?;
        let state = tls.state();
        if state.alpn_protocol() != Some(super::ALPN) {
            return Err(Error::Unauthorized);
        }
        let chain = state.peer_certificates().ok_or(Error::Unauthorized)?;
        let cert = chain.first().ok_or(Error::Unauthorized)?;
        let directory = map(cert)
            .filter(|k| !k.is_empty() && k.len() <= 256)
            .ok_or(Error::Unauthorized)?;
        // KernelConnection retains the authenticated chain. Bound the
        // variable part of the parked credential, including descriptors.
        let retained = chain
            .iter()
            .map(|c| c.len() + std::mem::size_of_val(c))
            .sum::<usize>();
        if retained + directory.len() > 896 {
            return Err(Error::TooLarge);
        }
        let identity = VerifiedPeer {
            directory: directory.into_boxed_slice(),
            fingerprint: lease::digest(&[cert]),
        };
        let (state, incoming, pending) = tls.into_parts();
        let (records, kernel) = state
            .dangerous_into_kernel_connection()
            .map_err(|_| Error::Transport)?;
        let suite = kernel
            .negotiated_cipher_suite()
            .tls13()
            .ok_or(Error::Transport)?;
        if !incoming.is_empty() {
            return Err(Error::Transport);
        }
        self.pending = pending;
        self.active = Some(Box::new(Traffic {
            kernel,
            records,
            suite,
            identity,
        }));
        Ok(())
    }
    pub fn pending(&self) -> &[u8] {
        self.handshake
            .as_ref()
            .map_or(&self.pending, |h| h.pending())
    }
    pub fn flush(&mut self, out: &mut dyn Write) -> Result<bool, Error> {
        if let Some(tls) = self.handshake.as_mut() {
            return wire::flush(tls, out);
        }
        while !self.pending.is_empty() {
            let Some(n) = wire::write(out, &self.pending)? else {
                return Ok(false);
            };
            self.pending.drain(..n);
        }
        self.pending = Vec::new();
        Ok(true)
    }
    pub fn encrypt(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.pending = self
            .active
            .as_mut()
            .ok_or(Error::Transport)?
            .seal(ContentType::ApplicationData, bytes)?;
        Ok(())
    }
}

impl Drop for Channel {
    // A refused record leaves the records before it decrypted in place.
    fn drop(&mut self) {
        self.incoming.zeroize();
    }
}

// Use the negotiated suite's record implementation unchanged, including
// its nonce construction, authentication, padding and inner content type.
fn next(
    record: &mut (u64, ConnectionTrafficSecrets),
    limit: u64,
) -> Result<(u64, AeadKey, Iv), Error> {
    let (sequence, material) = record;
    if *sequence >= limit {
        return Err(Error::Transport);
    }
    let ConnectionTrafficSecrets::Aes256Gcm { key, iv } = material else {
        return Err(Error::Configuration);
    };
    let key = AeadKey::from(<[u8; 32]>::try_from(key.as_ref()).map_err(|_| Error::Configuration)?);
    let iv: [u8; 12] = iv.as_ref().try_into().map_err(|_| Error::Configuration)?;
    let seq = *sequence;
    *sequence += 1;
    Ok((seq, key, iv.into()))
}

impl Traffic {
    fn seal(&mut self, typ: ContentType, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let (seq, key, iv) = next(
            &mut self.records.tx,
            self.suite.common.confidentiality_limit,
        )?;
        let message = OutboundPlainMessage {
            typ,
            version: ProtocolVersion::TLSv1_3,
            payload: OutboundChunks::Single(bytes),
        };
        Ok(self
            .suite
            .aead_alg
            .encrypter(key, iv)
            .encrypt(message, seq)
            .map_err(|_| Error::Transport)?
            .encode())
    }
    fn receive(
        &mut self,
        payload: &mut [u8],
        plain: &mut Vec<u8>,
        pending: &mut Vec<u8>,
    ) -> Result<(), Error> {
        let (seq, key, iv) = next(
            &mut self.records.rx,
            self.suite.common.confidentiality_limit,
        )?;
        let message = InboundOpaqueMessage::new(
            ContentType::ApplicationData,
            ProtocolVersion::TLSv1_2,
            payload,
        );
        let msg = self
            .suite
            .aead_alg
            .decrypter(key, iv)
            .decrypt(message, seq)
            .map_err(|_| Error::Transport)?;
        if msg.typ == ContentType::ApplicationData {
            plain.extend_from_slice(msg.payload);
        } else if msg.typ == ContentType::Handshake
            && let [24, 0, 0, 1, request @ 0..=1] = msg.payload
        {
            self.records.rx = self
                .kernel
                .update_rx_secret()
                .map_err(|_| Error::Transport)?;
            if *request == 1 {
                if pending.len() > MAX_FRAME_BYTES {
                    return Err(Error::TooLarge);
                }
                pending.extend(self.seal(ContentType::Handshake, &[24, 0, 0, 1, 0])?);
                self.records.tx = self
                    .kernel
                    .update_tx_secret()
                    .map_err(|_| Error::Transport)?;
            }
        } else {
            return Err(Error::Transport);
        }
        Ok(())
    }
}
