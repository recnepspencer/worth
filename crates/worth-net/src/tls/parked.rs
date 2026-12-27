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
    ConnectionTrafficSecrets, ContentType, ProtocolVersion, ServerConfig, Tls13CipherSuite,
};
use std::{io::Write, sync::Arc};
use worth_http::{AuthenticatedCaller, RecordLayer};
use zeroize::{Zeroize, Zeroizing};

type Handshake = RecordLayer<UnbufferedServerConnection>;
pub(crate) struct Channel {
    handshake: Option<Box<Handshake>>,
    active: Option<Box<Traffic>>,
    incoming: wire::Transit,
    pending: wire::Transit,
}
struct Traffic {
    kernel: KernelConnection<ServerConnectionData>,
    tx: Record,
    rx: Record,
    identity: VerifiedPeer,
}
pub(crate) struct VerifiedPeer {
    pub caller: AuthenticatedCaller,
    /// The certificate's digest until the peer subscribes, then the
    /// [audience](lease::audience) its cursors are signed for.
    pub audience: [u8; 32],
}
impl Channel {
    pub fn new(tls: Arc<ServerConfig>) -> Result<Self, Error> {
        let conn = UnbufferedServerConnection::new(tls).map_err(|_| Error::Configuration)?;
        Ok(Self {
            handshake: Some(Box::new(RecordLayer::new(conn))),
            active: None,
            incoming: None,
            pending: None,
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
    /// Signs the peer's cursors for `audience` from now on. A connection
    /// opens one stream, so nothing reads the certificate's digest again.
    pub fn subscribed(&mut self, audience: [u8; 32]) {
        if let Some(active) = &mut self.active {
            active.identity.audience = audience;
        }
    }
    pub(crate) fn receive(
        &mut self,
        data: &[u8],
        scratch: &mut [u8],
        map: impl FnOnce(&[u8]) -> Option<AuthenticatedCaller>,
    ) -> Result<Zeroizing<Vec<u8>>, Error> {
        self.incoming
            .get_or_insert_default()
            .extend_from_slice(data);
        // Feed exactly one record at a time until Finished. The next record
        // may already request a reciprocal update under the application keys.
        while let Some(tls) = self.handshake.as_mut() {
            let incoming = self.incoming.get_or_insert_default();
            let [_, _, _, hi, lo, ..] = incoming.as_slice() else {
                return Ok(Zeroizing::new(Vec::new()));
            };
            let size = 5 + usize::from(u16::from_be_bytes([*hi, *lo]));
            if size > MAX_FRAME_BYTES + 261 {
                return Err(Error::Transport);
            }
            let Some(record) = incoming.get(..size) else {
                return Ok(Zeroizing::new(Vec::new()));
            };
            if !tls.receive(record, scratch)?.is_empty() {
                return Err(Error::Transport);
            }
            incoming.drain(..size);
            if tls.ready() {
                self.establish(map)?;
                break;
            }
        }
        let active = self.active.as_mut().ok_or(Error::Transport)?;
        let mut plain = Zeroizing::new(Vec::new());
        let incoming = self.incoming.get_or_insert_default();
        let pending = self.pending.get_or_insert_default();
        let mut rest = incoming.as_mut_slice();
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
            active.receive(payload, &mut plain, pending)?;
            rest = tail;
        }
        let rest = rest.to_vec();
        incoming.zeroize();
        self.incoming = (!rest.is_empty()).then(|| Box::new(rest));
        if pending.is_empty() {
            self.pending = None;
        }
        Ok(plain)
    }
    fn establish(
        &mut self,
        map: impl FnOnce(&[u8]) -> Option<AuthenticatedCaller>,
    ) -> Result<(), Error> {
        let tls = self.handshake.take().ok_or(Error::Transport)?;
        let state = tls.state();
        if state.alpn_protocol() != Some(super::ALPN) {
            return Err(Error::Unauthorized);
        }
        let chain = state.peer_certificates().ok_or(Error::Unauthorized)?;
        let cert = chain.first().ok_or(Error::Unauthorized)?;
        let caller = map(cert)
            .filter(|c| (1..=256).contains(&c.principal_key.len()))
            .ok_or(Error::Unauthorized)?;
        // KernelConnection retains the authenticated chain. Bound the
        // variable part of the parked credential, including descriptors.
        let retained = chain
            .iter()
            .map(|c| c.len() + std::mem::size_of_val(c))
            .sum::<usize>();
        let named = caller.principal_key.len()
            + (caller.standing.as_ref()).map_or(0, |standing| standing.signed_out_by.len());
        if retained + named > 896 {
            return Err(Error::TooLarge);
        }
        let identity = VerifiedPeer {
            caller,
            audience: lease::digest(&[cert]),
        };
        let (state, incoming, pending) = tls.into_parts();
        let (records, kernel) = state
            .dangerous_into_kernel_connection()
            .map_err(|_| Error::Transport)?;
        if !incoming.is_empty() {
            return Err(Error::Transport);
        }
        self.pending = Some(Box::new(pending));
        self.active = Some(Box::new(Traffic {
            kernel,
            tx: Record::new(&records.tx)?,
            rx: Record::new(&records.rx)?,
            identity,
        }));
        Ok(())
    }
    pub fn pending(&self) -> &[u8] {
        match &self.handshake {
            Some(tls) => tls.pending(),
            None => self.pending.as_deref().map_or(&[], Vec::as_slice),
        }
    }
    pub fn flush(&mut self, out: &mut dyn Write) -> Result<bool, Error> {
        if let Some(tls) = self.handshake.as_mut() {
            return wire::flush(tls, out);
        }
        while let Some(pending) = self.pending.as_mut().filter(|p| !p.is_empty()) {
            let Some(n) = wire::write(out, pending)? else {
                return Ok(false);
            };
            pending.drain(..n);
        }
        self.pending = None;
        Ok(true)
    }
    pub fn encrypt(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let active = self.active.as_mut().ok_or(Error::Transport)?;
        let sealed = active.seal(ContentType::ApplicationData, bytes)?;
        self.pending = Some(Box::new(sealed));
        Ok(())
    }
}

impl Drop for Channel {
    // A refused record leaves the records before it decrypted in place.
    fn drop(&mut self) {
        if let Some(incoming) = &mut self.incoming {
            incoming.zeroize();
        }
    }
}

// One direction's record keys, kept as their bytes alone: the negotiated
// suite is always AES-256-GCM, so a parked peer need not carry the variant.
struct Record {
    sequence: u64,
    key: Zeroizing<[u8; 32]>,
    iv: [u8; 12],
}

impl Record {
    fn new((sequence, material): &(u64, ConnectionTrafficSecrets)) -> Result<Self, Error> {
        let ConnectionTrafficSecrets::Aes256Gcm { key, iv } = material else {
            return Err(Error::Configuration);
        };
        let mut held = Zeroizing::new([0; 32]);
        let key = key.as_ref();
        if key.len() != held.len() {
            return Err(Error::Configuration);
        }
        held.copy_from_slice(key);
        Ok(Self {
            sequence: *sequence,
            key: held,
            iv: iv.as_ref().try_into().map_err(|_| Error::Configuration)?,
        })
    }

    // Use the negotiated suite's record implementation unchanged, including
    // its nonce construction, authentication, padding and inner content type.
    fn next(&mut self, limit: u64) -> Result<(u64, AeadKey, Iv), Error> {
        let sequence = self.sequence;
        if sequence >= limit {
            return Err(Error::Transport);
        }
        self.sequence += 1;
        Ok((sequence, AeadKey::from(*self.key), self.iv.into()))
    }
}

impl Traffic {
    fn suite(&self) -> Result<&'static Tls13CipherSuite, Error> {
        let suite = self.kernel.negotiated_cipher_suite();
        suite.tls13().ok_or(Error::Transport)
    }
    fn seal(&mut self, typ: ContentType, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let suite = self.suite()?;
        let (seq, key, iv) = self.tx.next(suite.common.confidentiality_limit)?;
        let message = OutboundPlainMessage {
            typ,
            version: ProtocolVersion::TLSv1_3,
            payload: OutboundChunks::Single(bytes),
        };
        Ok(suite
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
        let suite = self.suite()?;
        let (seq, key, iv) = self.rx.next(suite.common.confidentiality_limit)?;
        let message = InboundOpaqueMessage::new(
            ContentType::ApplicationData,
            ProtocolVersion::TLSv1_2,
            payload,
        );
        let msg = suite
            .aead_alg
            .decrypter(key, iv)
            .decrypt(message, seq)
            .map_err(|_| Error::Transport)?;
        if msg.typ == ContentType::ApplicationData {
            plain.extend_from_slice(msg.payload);
        } else if msg.typ == ContentType::Handshake
            && let [24, 0, 0, 1, request @ 0..=1] = msg.payload
        {
            let rx = self.kernel.update_rx_secret();
            self.rx = Record::new(&rx.map_err(|_| Error::Transport)?)?;
            if *request == 1 {
                if pending.len() > MAX_FRAME_BYTES {
                    return Err(Error::TooLarge);
                }
                pending.extend(self.seal(ContentType::Handshake, &[24, 0, 0, 1, 0])?);
                let tx = self.kernel.update_tx_secret();
                self.tx = Record::new(&tx.map_err(|_| Error::Transport)?)?;
            }
        } else {
            return Err(Error::Transport);
        }
        Ok(())
    }
}
