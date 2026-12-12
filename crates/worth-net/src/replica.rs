//! Dedicated WorthBin tag, never a projection value. Both random challenges
//! travel inside mutually authenticated TLS. Each direction has an independent
//! AES-GCM key, and exactly one accepted sequence at any instant.
mod follow;
mod registration;
pub(crate) use registration::Session;
pub use registration::{RegistrationStatus, ReplicaIssue, ReplicaRegistration};
pub(crate) const REFUSED: u8 = 10;
use crate::{wire::report::packet, Error, MAX_FRAME_BYTES};
use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
pub(crate) use follow::Follower;
use worth_query_host::{ReplicaSite, ReseedReason};

pub(crate) type Digest = [u8; 32];
pub(crate) const CHUNK: usize = MAX_FRAME_BYTES - 64;
pub(crate) const HELLO: u8 = 0;
pub(crate) const WELCOME: u8 = 1;
pub(crate) const RESUME: u8 = 2;
pub(crate) const DATA: u8 = 3;
pub(crate) const CREDIT: u8 = 4;
pub(crate) const ACK: u8 = 5;
pub(crate) const READ: u8 = 6;
pub(crate) const ANSWER: u8 = 7;
pub(crate) const RESEED: u8 = 8;
pub(crate) const PING: u8 = 9;

pub(crate) fn reseed_code(reason: ReseedReason) -> [u8; 1] {
    match reason {
        ReseedReason::Retired => [1],
        ReseedReason::Diverged => [2],
    }
}
pub(crate) fn reseed_reason(bytes: &[u8]) -> Result<ReseedReason, Error> {
    match bytes {
        [1] => Ok(ReseedReason::Retired),
        [2] => Ok(ReseedReason::Diverged),
        _ => Err(Error::Invalid),
    }
}

pub(crate) fn handshake(kind: u8, channel: &Digest, nonce: &Digest) -> Result<Vec<u8>, Error> {
    packet(19, &[&[kind], channel, nonce])
}
pub(crate) fn challenge(data: &[u8], kind: u8, channel: &Digest) -> Result<Digest, Error> {
    let [tag, rest @ ..] = data else {
        return Err(Error::Invalid);
    };
    let (bound, nonce) = rest.split_first_chunk::<32>().ok_or(Error::Invalid)?;
    if *tag != kind || bound != channel {
        return Err(Error::Unauthorized);
    }
    nonce.try_into().map_err(|_| Error::Invalid)
}
struct Direction {
    key: LessSafeKey,
    sequence: u64,
    direction: u8,
}
impl Direction {
    fn new(site: &ReplicaSite, channel: Digest, id: Digest, direction: u8) -> Result<Self, Error> {
        let key = site.session_key(channel, id, direction);
        let key = UnboundKey::new(&AES_256_GCM, &key).map_err(|_| Error::Configuration)?;
        Ok(Self {
            key: LessSafeKey::new(key),
            sequence: 0,
            direction,
        })
    }
    fn nonce(&mut self) -> Result<Nonce, Error> {
        let mut bytes = [0; 12];
        bytes
            .split_at_mut(4)
            .1
            .copy_from_slice(&self.sequence.to_be_bytes());
        self.sequence = self.sequence.checked_add(1).ok_or(Error::Invalid)?;
        Ok(Nonce::assume_unique_for_key(bytes))
    }
    fn aad(&self, channel: &Digest, header: &[u8], len: usize) -> Result<Aad<Vec<u8>>, Error> {
        let size = u16::try_from(len).map_err(|_| Error::TooLarge)?;
        Ok(Aad::from(
            [
                b"worth/1/WAL".as_slice(),
                channel,
                &[self.direction],
                &self.sequence.to_be_bytes(),
                header,
                &size.to_be_bytes(),
            ]
            .concat(),
        ))
    }
}
pub(crate) struct Sealed {
    tx: Direction,
    rx: Direction,
    channel: Digest,
    pub id: Digest,
}
pub(crate) struct Message {
    pub kind: u8,
    pub handle: u64,
    pub offset: usize,
    pub last: bool,
    pub data: Vec<u8>,
}
impl Sealed {
    pub fn new(
        site: &ReplicaSite,
        channel: Digest,
        client: Digest,
        server: Digest,
        is_server: bool,
    ) -> Result<Self, Error> {
        let id = ReplicaSite::connection(channel, client, server);
        let tx = Direction::new(site, channel, id, u8::from(is_server))?;
        let rx = Direction::new(site, channel, id, u8::from(!is_server))?;
        Ok(Self {
            tx,
            rx,
            channel,
            id,
        })
    }
    pub fn control(&mut self, kind: u8, data: &[u8]) -> Result<Vec<u8>, Error> {
        self.seal(kind, 0, 0, true, data)
    }
    pub fn seal(
        &mut self,
        kind: u8,
        handle: u64,
        offset: usize,
        last: bool,
        data: &[u8],
    ) -> Result<Vec<u8>, Error> {
        if data.len() > CHUNK {
            return Err(Error::TooLarge);
        }
        let offset = u32::try_from(offset).map_err(|_| Error::TooLarge)?;
        let header = [
            &[kind, u8::from(last)][..],
            &handle.to_be_bytes(),
            &offset.to_be_bytes(),
        ]
        .concat();
        let aad = self.tx.aad(&self.channel, &header, data.len())?;
        let nonce = self.tx.nonce()?;
        let mut bytes = data.to_vec();
        self.tx
            .key
            .seal_in_place_append_tag(nonce, aad, &mut bytes)
            .map_err(|_| Error::Transport)?;
        packet(19, &[&header, &bytes])
    }
    pub fn open(&mut self, bytes: &[u8]) -> Result<Message, Error> {
        let (header, encrypted) = bytes.split_first_chunk::<14>().ok_or(Error::Invalid)?;
        let len = encrypted
            .len()
            .checked_sub(16)
            .filter(|&n| n <= CHUNK)
            .ok_or(Error::Invalid)?;
        let aad = self.rx.aad(&self.channel, header, len)?;
        let nonce = self.rx.nonce()?;
        let mut data = encrypted.to_vec();
        self.rx
            .key
            .open_in_place(nonce, aad, &mut data)
            .map_err(|_| Error::Unauthorized)?;
        data.truncate(len);
        let [kind, last, rest @ ..] = *header;
        let (handle, offset) = rest.split_at(8);
        let handle = u64::from_be_bytes(handle.try_into().map_err(|_| Error::Invalid)?);
        let offset = usize::try_from(u32::from_be_bytes(
            offset.try_into().map_err(|_| Error::Invalid)?,
        ))
        .map_err(|_| Error::Invalid)?;
        if last > 1 || (kind != DATA && (handle != 0 || offset != 0 || last == 0)) {
            return Err(Error::Invalid);
        }
        Ok(Message {
            kind,
            handle,
            offset,
            last: last == 1,
            data,
        })
    }
}
