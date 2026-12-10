//! The authenticated ciphers a secret's payload may be sealed with.

use aes_gcm::Aes256Gcm;
use chacha20poly1305::aead::{AeadInPlace, KeyInit};
use chacha20poly1305::{Tag, XChaCha20Poly1305};

use super::DataKey;
use crate::{Error, InlineBytes};

/// The width of every suite's authentication tag.
pub(super) const TAG_BYTES: usize = 16;

/// The AEAD a secret's payload is sealed with, recorded in its envelope.
///
/// Both suites take 256-bit keys, so a quantum key search (Grover) leaves
/// them 128 bits of strength. Decoding refuses a tag no suite declares.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CipherSuite {
    /// XChaCha20-Poly1305 under a 192-bit random nonce.
    #[default]
    XChaCha20Poly1305,
    /// AES-256-GCM under a 96-bit random nonce. Each data key seals one
    /// field's few revisions, far below GCM's random-nonce bound.
    Aes256Gcm,
}

impl CipherSuite {
    /// The suite's wire tag.
    pub const fn tag(self) -> u8 {
        match self {
            Self::XChaCha20Poly1305 => 1,
            Self::Aes256Gcm => 2,
        }
    }

    /// The suite `tag` names, or [`Error::UnknownTag`].
    pub fn from_tag(tag: u8) -> Result<Self, Error> {
        match tag {
            1 => Ok(Self::XChaCha20Poly1305),
            2 => Ok(Self::Aes256Gcm),
            _ => Err(Error::UnknownTag {
                tag: u16::from(tag),
            }),
        }
    }

    /// The width of the suite's nonce.
    pub const fn nonce_len(self) -> usize {
        match self {
            Self::XChaCha20Poly1305 => 24,
            Self::Aes256Gcm => 12,
        }
    }

    /// Encrypts `buffer` in place under `key`, returning the tag.
    pub(super) fn seal(
        self,
        key: &DataKey,
        nonce: &[u8],
        associated: &[u8],
        buffer: &mut [u8],
    ) -> Result<[u8; TAG_BYTES], Error> {
        let too_large = Error::TooLarge {
            length: buffer.len(),
            maximum: InlineBytes::MAXIMUM_LENGTH,
        };
        let tag = match self {
            Self::XChaCha20Poly1305 => XChaCha20Poly1305::new(key.expose().into())
                .encrypt_in_place_detached(fixed::<24>(nonce)?.into(), associated, buffer),
            Self::Aes256Gcm => Aes256Gcm::new(key.expose().into()).encrypt_in_place_detached(
                fixed::<12>(nonce)?.into(),
                associated,
                buffer,
            ),
        }
        .map_err(|_| too_large)?;
        Ok(tag.into())
    }

    /// Decrypts `buffer` in place under `key` if `tag` authenticates it.
    pub(super) fn open(
        self,
        key: &DataKey,
        nonce: &[u8],
        associated: &[u8],
        buffer: &mut [u8],
        tag: &[u8; TAG_BYTES],
    ) -> Result<(), Error> {
        let tag = Tag::from(*tag);
        match self {
            Self::XChaCha20Poly1305 => XChaCha20Poly1305::new(key.expose().into())
                .decrypt_in_place_detached(fixed::<24>(nonce)?.into(), associated, buffer, &tag),
            Self::Aes256Gcm => Aes256Gcm::new(key.expose().into()).decrypt_in_place_detached(
                fixed::<12>(nonce)?.into(),
                associated,
                buffer,
                &tag,
            ),
        }
        .map_err(|_| Error::SecretTampered)
    }
}

/// `nonce` as exactly `N` bytes; any other width is a framing fault.
fn fixed<const N: usize>(nonce: &[u8]) -> Result<&[u8; N], Error> {
    nonce.try_into().map_err(|_| Error::SecretTampered)
}
