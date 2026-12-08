use std::sync::OnceLock;

use data_encoding::BASE64URL_NOPAD;
use ring::{
    hmac::{self, Key, HMAC_SHA256},
    rand::{SecureRandom, SystemRandom},
};

use crate::protocol::ProblemDetails;

const PREFIX: &[u8] = b"worth.http.sse.cursor.v1";
const CURSOR_BYTES: usize = 16 + 8 + 32;

/// A continuation of a peer's event sequence. The binding never goes on the wire.
pub(super) struct EventCursor {
    salt: [u8; 16],
    sequence: u64,
    binding: [u8; 32],
}

impl EventCursor {
    pub(super) fn open(token: Option<&str>, binding: [u8; 32]) -> Result<Self, ProblemDetails> {
        let key = key()?;
        if let Some(token) = token {
            if token.len() != BASE64URL_NOPAD.encode_len(CURSOR_BYTES) {
                return Err(ProblemDetails::bad_request());
            }
            let mut bytes = [0; CURSOR_BYTES];
            BASE64URL_NOPAD
                .decode_mut(token.as_bytes(), &mut bytes)
                .map_err(|_| ProblemDetails::bad_request())?;
            let salt = bytes[..16].try_into().unwrap();
            let sequence = u64::from_be_bytes(bytes[16..24].try_into().unwrap());
            let cursor = Self {
                salt,
                sequence,
                binding,
            };
            hmac::verify(key, &cursor.authenticated_bytes(), &bytes[24..])
                .map_err(|_| ProblemDetails::bad_request())?;
            return Ok(cursor);
        }
        let mut salt = [0; 16];
        SystemRandom::new()
            .fill(&mut salt)
            .map_err(|_| ProblemDetails::internal())?;
        Ok(Self {
            salt,
            sequence: 0,
            binding,
        })
    }

    pub(super) fn next(&mut self) -> Option<String> {
        self.sequence = self.sequence.checked_add(1)?;
        let mut bytes = [0; CURSOR_BYTES];
        bytes[..16].copy_from_slice(&self.salt);
        bytes[16..24].copy_from_slice(&self.sequence.to_be_bytes());
        let tag = hmac::sign(key().ok()?, &self.authenticated_bytes());
        bytes[24..].copy_from_slice(tag.as_ref());
        Some(BASE64URL_NOPAD.encode(&bytes))
    }

    fn authenticated_bytes(&self) -> [u8; PREFIX.len() + 56] {
        let mut bytes = [0; PREFIX.len() + 56];
        let (prefix, body) = bytes.split_at_mut(PREFIX.len());
        prefix.copy_from_slice(PREFIX);
        body[..16].copy_from_slice(&self.salt);
        body[16..24].copy_from_slice(&self.sequence.to_be_bytes());
        body[24..].copy_from_slice(&self.binding);
        bytes
    }
}

fn key() -> Result<&'static Key, ProblemDetails> {
    static KEY: OnceLock<Option<Key>> = OnceLock::new();
    KEY.get_or_init(|| Key::generate(HMAC_SHA256, &SystemRandom::new()).ok())
        .as_ref()
        .ok_or_else(ProblemDetails::internal)
}
