//! The revocation delta an identity home signs for other homes: its
//! epoch, the families and sign-outs whose tokens may still be live, the
//! keys it trusts and those it retired, and when it was issued.
use crate::{key_id::KeyId, keys::HybridSigningKey, Error, HybridVerifyingKey};
use worth_query_decl::WorthBinaryValue;
use worth_value::{decode_admitted, encode_column, DecodeBudget, InlineBytes, Timestamp};

/// Domain-separates a delta's signature from every token's.
const DELTA_DOMAIN: &[u8] = b"worth.sso.revocation-delta.v1\0";

/// The principal's tokens of a session begun before its `sign_outs`-th
/// sign-out everywhere are refused. Deactivating a principal signs it out
/// everywhere.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PrincipalCutoff {
    pub principal_key: Box<[u8]>,
    pub sign_outs: u64,
}

/// What an identity home's watermark says: every revocation whose tokens
/// may still be unexpired, as of `issued_at`.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevocationDelta {
    /// Grows with every publish, heartbeats included.
    pub epoch: u64,
    /// Zero-based page index within `epoch`.
    pub page: u32,
    /// Total number of pages in `epoch` (`>= 1`).
    pub page_count: u32,
    pub revoked_families: Vec<[u8; 16]>,
    pub deactivated_principals: Vec<PrincipalCutoff>,
    /// The keys whose tokens verify: the active key and retiring ones.
    pub active_kids: Vec<KeyId>,
    pub retired_kids: Vec<KeyId>,
    pub issued_at: Timestamp,
}

/// A signed delta as it travels: a `WorthBinaryValue` whose last field is
/// the ML-DSA-65 signature followed by the Ed25519 one, so its final
/// 3,373 bytes are the signature and its last 64 the Ed25519 half.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SignedRevocationDelta(Box<[u8]>);

impl SignedRevocationDelta {
    /// Bytes as received; nothing is trusted until a cache verifies them.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.principal_cutoff")]
struct Cutoff {
    principal: InlineBytes,
    sign_outs: u64,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.revocation_delta")]
struct Body {
    epoch: u64,
    page: u32,
    page_count: u32,
    revoked_families: Vec<[u8; 16]>,
    deactivated_principals: Vec<Cutoff>,
    active_kids: Vec<[u8; 32]>,
    retired_kids: Vec<[u8; 32]>,
    issued_at: Timestamp,
}

#[derive(WorthBinaryValue)]
#[worth(namespace = "worth.sso.signed_revocation_delta")]
struct Signed {
    kid: [u8; 32],
    body: InlineBytes,
    signature: InlineBytes,
}

fn signed_bytes(kid: [u8; 32], body: &[u8]) -> Vec<u8> {
    [DELTA_DOMAIN, &kid, body].concat()
}

impl RevocationDelta {
    pub(crate) fn sign(&self, key: &HybridSigningKey) -> Result<SignedRevocationDelta, Error> {
        let body = Body {
            epoch: self.epoch,
            page: self.page,
            page_count: self.page_count,
            revoked_families: self.revoked_families.clone(),
            deactivated_principals: (self.deactivated_principals.iter())
                .map(|c| {
                    Ok(Cutoff {
                        principal: InlineBytes::try_new(&*c.principal_key)?,
                        sign_outs: c.sign_outs,
                    })
                })
                .collect::<Result<_, Error>>()?,
            active_kids: self.active_kids.iter().map(|k| k.to_bytes()).collect(),
            retired_kids: self.retired_kids.iter().map(|k| k.to_bytes()).collect(),
            issued_at: self.issued_at,
        };
        let body = encode_column(&body)?.into_vec();
        let kid = key.key_id().to_bytes();
        let signature = key.sign(&signed_bytes(kid, &body))?;
        let signed = Signed {
            kid,
            body: InlineBytes::try_new(body)?,
            signature: InlineBytes::try_new(signature)?,
        };
        Ok(SignedRevocationDelta(
            encode_column(&signed)?.into_vec().into(),
        ))
    }
}

impl SignedRevocationDelta {
    /// The key it names as its signer.
    pub(crate) fn signer(&self) -> Result<KeyId, Error> {
        Ok(KeyId::new(self.decode()?.kid))
    }

    /// The delta, once both halves of `key`'s signature verify.
    pub(crate) fn open(&self, key: &HybridVerifyingKey) -> Result<RevocationDelta, Error> {
        let signed = self.decode()?;
        let message = signed_bytes(signed.kid, signed.body.as_bytes());
        if signed.kid != key.key_id().to_bytes()
            || !key.verifies_hybrid(&message, signed.signature.as_bytes())
        {
            return Err(Error::DeltaRefused);
        }
        let body = decode_admitted::<Body>(signed.body.as_bytes(), DecodeBudget::STORED)
            .map_err(|_| Error::DeltaRefused)?;
        Ok(RevocationDelta {
            epoch: body.epoch,
            page: body.page,
            page_count: body.page_count,
            revoked_families: body.revoked_families,
            deactivated_principals: (body.deactivated_principals.into_iter())
                .map(|c| PrincipalCutoff {
                    principal_key: c.principal.as_bytes().into(),
                    sign_outs: c.sign_outs,
                })
                .collect(),
            active_kids: body.active_kids.into_iter().map(KeyId::new).collect(),
            retired_kids: body.retired_kids.into_iter().map(KeyId::new).collect(),
            issued_at: body.issued_at,
        })
    }

    fn decode(&self) -> Result<Signed, Error> {
        decode_admitted::<Signed>(&self.0, DecodeBudget::STORED).map_err(|_| Error::DeltaRefused)
    }
}
