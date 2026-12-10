//! Algorithm-tagged webhook signatures and the tenant keys that verify
//! them. The tag travels with the signature (`<tag>=<hex>`), and a key
//! verifies only signatures of its own algorithm, so no signature is ever
//! read under an algorithm its sender did not choose:
//!
//! - `hmac-sha256` — a shared 256-bit secret (Grover-safe);
//! - `ml-dsa-65` — FIPS 204 ML-DSA-65;
//! - `hybrid-ed25519-ml-dsa-65` — `<ed25519 hex>.<ml-dsa-65 hex>`, both
//!   over the same signing input, and both must verify;
//! - `ed25519-legacy` — Ed25519 alone, for senders that cannot sign
//!   post-quantum; a tenant opts in by configuring such a key.

use aws_lc_rs::hmac;
use aws_lc_rs::signature::{ParsedPublicKey, ED25519, ML_DSA_65};

use crate::error::Error;
use crate::message::{hex, unhex};

const ED25519_SIGNATURE: usize = 64;
const ML_DSA_65_SIGNATURE: usize = 3309;

/// One algorithm-tagged signature, as the `worth-webhook-signature`
/// header carries it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WebhookSignature {
    HmacSha256([u8; 32]),
    MlDsa65(Vec<u8>),
    HybridEd25519MlDsa65 {
        ed25519: Vec<u8>,
        ml_dsa_65: Vec<u8>,
    },
    Ed25519Legacy(Vec<u8>),
}

/// `text` as bytes when it is hex of exactly `len` bytes.
fn bytes_of(text: &str, len: usize) -> Option<Vec<u8>> {
    if text.len() != len.saturating_mul(2) {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    let mut rest = text;
    while !rest.is_empty() {
        let (pair, tail) = rest.split_at_checked(2)?;
        out.push(unhex::<1>(pair)?.first().copied()?);
        rest = tail;
    }
    Some(out)
}

impl WebhookSignature {
    /// The header value: `<tag>=<hex>`.
    pub fn header_value(&self) -> String {
        match self {
            Self::HmacSha256(tag) => format!("hmac-sha256={}", hex(tag)),
            Self::MlDsa65(signature) => format!("ml-dsa-65={}", hex(signature)),
            Self::HybridEd25519MlDsa65 { ed25519, ml_dsa_65 } => {
                format!(
                    "hybrid-ed25519-ml-dsa-65={}.{}",
                    hex(ed25519),
                    hex(ml_dsa_65)
                )
            }
            Self::Ed25519Legacy(signature) => format!("ed25519-legacy={}", hex(signature)),
        }
    }

    /// The signature header value `text` carries; `None` for an unknown
    /// tag or a signature of the wrong length.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let (tag, value) = text.split_once('=')?;
        Some(match tag {
            "hmac-sha256" => Self::HmacSha256(unhex::<32>(value)?),
            "ml-dsa-65" => Self::MlDsa65(bytes_of(value, ML_DSA_65_SIGNATURE)?),
            "hybrid-ed25519-ml-dsa-65" => {
                let (ed25519, ml_dsa_65) = value.split_once('.')?;
                Self::HybridEd25519MlDsa65 {
                    ed25519: bytes_of(ed25519, ED25519_SIGNATURE)?,
                    ml_dsa_65: bytes_of(ml_dsa_65, ML_DSA_65_SIGNATURE)?,
                }
            }
            "ed25519-legacy" => Self::Ed25519Legacy(bytes_of(value, ED25519_SIGNATURE)?),
            _ => return None,
        })
    }
}

/// One tenant key of one epoch: it verifies signatures of its own
/// algorithm only.
pub enum WebhookVerifier {
    HmacSha256(hmac::Key),
    MlDsa65(ParsedPublicKey),
    HybridEd25519MlDsa65 {
        ed25519: ParsedPublicKey,
        ml_dsa_65: ParsedPublicKey,
    },
    Ed25519Legacy(ParsedPublicKey),
}

fn parsed(
    algorithm: &'static aws_lc_rs::signature::EdDSAParameters,
    key: &[u8],
) -> Result<ParsedPublicKey, Error> {
    ParsedPublicKey::new(algorithm, key).map_err(|_| Error::Config {
        why: "the webhook public key is not a valid Ed25519 key",
    })
}

fn parsed_ml_dsa(key: &[u8]) -> Result<ParsedPublicKey, Error> {
    ParsedPublicKey::new(&ML_DSA_65, key).map_err(|_| Error::Config {
        why: "the webhook public key is not a valid ML-DSA-65 key",
    })
}

impl WebhookVerifier {
    /// A shared HMAC-SHA256 secret of at least 32 bytes.
    pub fn hmac_sha256(secret: &[u8]) -> Result<Self, Error> {
        if secret.len() < 32 {
            return Err(Error::Config {
                why: "an HMAC-SHA256 webhook secret holds at least 32 bytes",
            });
        }
        Ok(Self::HmacSha256(hmac::Key::new(hmac::HMAC_SHA256, secret)))
    }

    /// An ML-DSA-65 public key (raw or SubjectPublicKeyInfo DER).
    pub fn ml_dsa_65(public_key: &[u8]) -> Result<Self, Error> {
        Ok(Self::MlDsa65(parsed_ml_dsa(public_key)?))
    }

    /// An Ed25519 and an ML-DSA-65 public key; both signatures must verify.
    pub fn hybrid_ed25519_ml_dsa_65(ed25519: &[u8], ml_dsa_65: &[u8]) -> Result<Self, Error> {
        Ok(Self::HybridEd25519MlDsa65 {
            ed25519: parsed(&ED25519, ed25519)?,
            ml_dsa_65: parsed_ml_dsa(ml_dsa_65)?,
        })
    }

    /// An Ed25519-only public key, for a legacy sender that cannot sign
    /// post-quantum. Never a default: configure it explicitly.
    pub fn ed25519_legacy(public_key: &[u8]) -> Result<Self, Error> {
        Ok(Self::Ed25519Legacy(parsed(&ED25519, public_key)?))
    }

    /// Whether `signature` verifies over `input` under this key; a
    /// signature of another algorithm never does. The HMAC compare is
    /// constant-time, and a hybrid checks both halves before answering.
    pub(crate) fn verifies(&self, signature: &WebhookSignature, input: &[u8]) -> bool {
        use WebhookSignature as S;
        match (self, signature) {
            (Self::HmacSha256(key), S::HmacSha256(tag)) => hmac::verify(key, input, tag).is_ok(),
            (Self::MlDsa65(key), S::MlDsa65(sig)) => key.verify_sig(input, sig).is_ok(),
            (
                Self::HybridEd25519MlDsa65 { ed25519, ml_dsa_65 },
                S::HybridEd25519MlDsa65 {
                    ed25519: ed_sig,
                    ml_dsa_65: ml_sig,
                },
            ) => {
                let classical = ed25519.verify_sig(input, ed_sig).is_ok();
                let post_quantum = ml_dsa_65.verify_sig(input, ml_sig).is_ok();
                classical & post_quantum
            }
            (Self::Ed25519Legacy(key), S::Ed25519Legacy(sig)) => key.verify_sig(input, sig).is_ok(),
            (
                Self::HmacSha256(_)
                | Self::MlDsa65(_)
                | Self::HybridEd25519MlDsa65 { .. }
                | Self::Ed25519Legacy(_),
                S::HmacSha256(_)
                | S::MlDsa65(_)
                | S::HybridEd25519MlDsa65 { .. }
                | S::Ed25519Legacy(_),
            ) => false,
        }
    }
}
