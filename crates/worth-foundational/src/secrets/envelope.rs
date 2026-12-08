use std::fmt;

use crate::facade::InlineBytes;

use super::{KeyVersion, KmsScopeName, SecretDigest, SecretFieldSummary};

const MAGIC: &[u8] = b"worth.secret.envelope\0\x01";
const SALT_WIDTH: usize = 32;
const TAG_WIDTH: usize = 16;

/// The version-one envelope's encrypted bytes and their public metadata.
/// Reading the frame alone grants no authority to authenticate or reveal it.
pub struct SecretEnvelopeV1<'a> {
    summary: SecretFieldSummary,
    wrapped_dek: &'a [u8],
    nonce: [u8; 24],
    ciphertext: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SecretEnvelopeFrameDenial;

impl fmt::Display for SecretEnvelopeFrameDenial {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str("invalid version-one secret envelope frame")
    }
}

impl std::error::Error for SecretEnvelopeFrameDenial {}

impl fmt::Debug for SecretEnvelopeV1<'_> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("SecretEnvelopeV1")
            .field("summary", &self.summary)
            .finish_non_exhaustive()
    }
}

impl<'a> SecretEnvelopeV1<'a> {
    pub fn from_parts(
        summary: SecretFieldSummary,
        wrapped_dek: &'a [u8],
        nonce: [u8; 24],
        ciphertext: &'a [u8],
    ) -> Result<Self, SecretEnvelopeFrameDenial> {
        if wrapped_dek.is_empty() || ciphertext.len() < SALT_WIDTH + TAG_WIDTH {
            return Err(SecretEnvelopeFrameDenial);
        }
        Ok(Self {
            summary,
            wrapped_dek,
            nonce,
            ciphertext,
        })
    }

    pub fn summary(&self) -> &SecretFieldSummary {
        &self.summary
    }

    pub fn wrapped_dek(&self) -> &'a [u8] {
        self.wrapped_dek
    }

    pub fn nonce(&self) -> &[u8; 24] {
        &self.nonce
    }

    pub fn ciphertext(&self) -> &'a [u8] {
        self.ciphertext
    }

    /// Persistence codec using the existing native opaque scalar frame.
    pub fn encode(&self) -> Result<InlineBytes, SecretEnvelopeFrameDenial> {
        let scope = self.summary.kms_scope.as_str().as_bytes();
        let scope_len = u32::try_from(scope.len()).map_err(|_| SecretEnvelopeFrameDenial)?;
        let wrapped_len =
            u32::try_from(self.wrapped_dek.len()).map_err(|_| SecretEnvelopeFrameDenial)?;
        let size = [
            MAGIC.len(),
            4 + 4 + 32 + 4 + self.nonce.len(),
            scope.len(),
            self.wrapped_dek.len(),
            self.ciphertext.len(),
        ]
        .into_iter()
        .try_fold(0usize, usize::checked_add)
        .ok_or(SecretEnvelopeFrameDenial)?;
        InlineBytes::admit_length(size).map_err(|_| SecretEnvelopeFrameDenial)?;
        let mut frame = Vec::new();
        frame
            .try_reserve_exact(size)
            .map_err(|_| SecretEnvelopeFrameDenial)?;
        frame.extend_from_slice(MAGIC);
        frame.extend_from_slice(&self.summary.key_version.get().to_le_bytes());
        frame.extend_from_slice(&scope_len.to_le_bytes());
        frame.extend_from_slice(scope);
        frame.extend_from_slice(&self.summary.digest.bytes());
        frame.extend_from_slice(&wrapped_len.to_le_bytes());
        frame.extend_from_slice(self.wrapped_dek);
        frame.extend_from_slice(&self.nonce);
        frame.extend_from_slice(self.ciphertext);
        InlineBytes::try_new(frame).map_err(|_| SecretEnvelopeFrameDenial)
    }

    /// Parses ciphertext by reference, including for summary-only projection.
    pub fn decode(bytes: &'a InlineBytes) -> Result<Self, SecretEnvelopeFrameDenial> {
        let mut frame = bytes
            .as_bytes()
            .strip_prefix(MAGIC)
            .ok_or(SecretEnvelopeFrameDenial)?;
        let key_version = KeyVersion::new(u32::from_le_bytes(take_array(&mut frame)?));
        let scope = std::str::from_utf8(take_prefixed(&mut frame)?)
            .map_err(|_| SecretEnvelopeFrameDenial)?;
        let kms_scope = KmsScopeName::new(scope).ok_or(SecretEnvelopeFrameDenial)?;
        let digest = SecretDigest::from_bytes(take_array(&mut frame)?);
        let wrapped_dek = take_prefixed(&mut frame)?;
        let nonce = take_array(&mut frame)?;
        Self::from_parts(
            SecretFieldSummary {
                digest,
                key_version,
                kms_scope,
            },
            wrapped_dek,
            nonce,
            frame,
        )
    }
}

fn take_array<const N: usize>(frame: &mut &[u8]) -> Result<[u8; N], SecretEnvelopeFrameDenial> {
    let (bytes, rest) = frame
        .split_first_chunk::<N>()
        .ok_or(SecretEnvelopeFrameDenial)?;
    *frame = rest;
    Ok(*bytes)
}

fn take_prefixed<'a>(frame: &mut &'a [u8]) -> Result<&'a [u8], SecretEnvelopeFrameDenial> {
    let size = u32::from_le_bytes(take_array(frame)?) as usize;
    let (bytes, rest) = frame
        .split_at_checked(size)
        .ok_or(SecretEnvelopeFrameDenial)?;
    *frame = rest;
    Ok(bytes)
}
