//! A resumable cursor signs only the peer, projection, disclosed page,
//! local sequence and absolute expiry. The signing key is stable across reconnects.
use crate::Error;
use aws_lc_rs::{
    digest::{Context, SHA256},
    signature::{Ed25519KeyPair, UnparsedPublicKey, ED25519},
};
use std::{fmt::Write, time::Duration};
use worth_query_host::Timestamp;
pub(crate) const CURSOR_LEN: usize = 224;
pub(crate) const LIFETIME: Duration = Duration::from_secs(30);

pub(crate) fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut ctx = Context::new(&SHA256);
    for part in parts {
        ctx.update(&u64::try_from(part.len()).unwrap_or(u64::MAX).to_be_bytes());
        ctx.update(part);
    }
    let mut bytes = [0; 32];
    bytes.copy_from_slice(ctx.finish().as_ref());
    bytes
}

pub(crate) fn audience(cert: &[u8], path: &str, params: &[u8]) -> [u8; 32] {
    digest(&[b"worth/1 projection", cert, path.as_bytes(), params])
}

pub(crate) struct Lease {
    pub sequence: u64,
    pub until: Timestamp,
    pub page: [u8; 32],
}
impl Lease {
    pub fn issue(&self, key: &Ed25519KeyPair, peer: &[u8; 32]) -> Result<String, Error> {
        let message = [
            peer.as_slice(),
            &self.sequence.to_be_bytes(),
            &self.until.unix_micros().to_be_bytes(),
            &self.page,
        ]
        .concat();
        let sig = key.sign(&message);
        let mut cursor = String::with_capacity(CURSOR_LEN);
        for byte in message.iter().skip(32).chain(sig.as_ref()) {
            write!(cursor, "{byte:02x}").map_err(|_| Error::Invalid)?;
        }
        Ok(cursor)
    }
    pub fn verify(key: &[u8], peer: &[u8; 32], cursor: &str) -> Option<Self> {
        if cursor.len() != CURSOR_LEN || !cursor.is_ascii() {
            return None;
        }
        let bytes = cursor
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).ok()?, 16).ok())
            .collect::<Option<Vec<_>>>()?;
        let (body, sig) = bytes.split_at_checked(48)?;
        let message = [peer.as_slice(), body].concat();
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&message, sig)
            .ok()?;
        let (seq, tail) = body.split_at_checked(8)?;
        let (until, page) = tail.split_at_checked(8)?;
        Some(Self {
            sequence: u64::from_be_bytes(seq.try_into().ok()?),
            until: Timestamp::from_unix_micros(i64::from_be_bytes(until.try_into().ok()?)),
            page: page.try_into().ok()?,
        })
    }
}
