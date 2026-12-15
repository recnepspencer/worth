//! COSE public keys (RFC 9053) as authenticators send them, and the
//! signatures they verify.
use super::cbor::Cbor;
use aws_lc_rs::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_ASN1, ED25519};

/// A passkey's signature algorithm, by its COSE identifier. New
/// algorithms, such as an ML-DSA hybrid, join as further variants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CoseAlg {
    /// ECDSA over P-256 with SHA-256 (`-7`).
    Es256,
    /// Ed25519 (`-8`).
    EdDsa,
}

impl CoseAlg {
    /// Every algorithm a passkey may register with, most preferred first.
    pub const SUPPORTED: [Self; 2] = [Self::EdDsa, Self::Es256];

    pub const fn id(self) -> i64 {
        match self {
            Self::Es256 => -7,
            Self::EdDsa => -8,
        }
    }

    pub const fn from_id(id: i64) -> Option<Self> {
        match id {
            -7 => Some(Self::Es256),
            -8 => Some(Self::EdDsa),
            _ => None,
        }
    }
}

/// A passkey's public key: an uncompressed P-256 point, or a raw Ed25519
/// key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoseKey {
    pub alg: CoseAlg,
    pub public: Vec<u8>,
}

impl CoseKey {
    /// Reads a COSE_Key map, refusing one whose type, curve or length does
    /// not fit its algorithm.
    pub(crate) fn from_cose(key: &Cbor<'_>) -> Option<Self> {
        let int = |label| key.int_key(label).and_then(Cbor::as_int);
        let bytes = |label| key.int_key(label).and_then(Cbor::as_bytes);
        let alg = CoseAlg::from_id(int(3)?)?;
        let x = bytes(-2).filter(|x| x.len() == 32)?;
        let public = match alg {
            // EC2 on P-256.
            CoseAlg::Es256 if int(1)? == 2 && int(-1)? == 1 => {
                let y = bytes(-3).filter(|y| y.len() == 32)?;
                [&[4], x, y].concat()
            }
            // OKP on Ed25519.
            CoseAlg::EdDsa if int(1)? == 1 && int(-1)? == 6 => x.to_vec(),
            CoseAlg::Es256 | CoseAlg::EdDsa => return None,
        };
        Some(Self { alg, public })
    }

    /// A key as the identity home stored it.
    pub(crate) fn stored(alg: i64, public: &[u8]) -> Option<Self> {
        Some(Self {
            alg: CoseAlg::from_id(alg)?,
            public: public.to_vec(),
        })
    }

    pub(crate) fn verifies(&self, message: &[u8], signature: &[u8]) -> bool {
        match self.alg {
            CoseAlg::Es256 => UnparsedPublicKey::new(&ECDSA_P256_SHA256_ASN1, &self.public)
                .verify(message, signature),
            CoseAlg::EdDsa => {
                UnparsedPublicKey::new(&ED25519, &self.public).verify(message, signature)
            }
        }
        .is_ok()
    }
}
