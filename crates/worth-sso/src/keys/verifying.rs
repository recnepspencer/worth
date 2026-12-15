use crate::{
    claims::TokenClaims,
    framing::UnverifiedToken,
    key_id::KeyId,
    policy::{InteropAlg, TokenAlg, TokenPolicy},
    Error,
};
use aws_lc_rs::error::KeyRejected;
use aws_lc_rs::signature::{ParsedPublicKey, ECDSA_P256_SHA256_FIXED, ED25519, ML_DSA_65};
use std::fmt;
use worth_query_host::{Derivation, Domain, Timestamp};

const ML_DSA_65_PUBLIC: usize = 1952;
const ML_DSA_65_SIGNATURE: usize = 3309;
const ED25519_PUBLIC: usize = 32;

/// The public half of a hybrid signing key.
#[derive(Clone)]
pub struct HybridVerifyingKey {
    id: KeyId,
    ml_dsa_65: PublicKey,
    ed25519: PublicKey,
    eddsa_interop: Option<PublicKey>,
    es256_interop: Option<PublicKey>,
}

#[derive(Clone)]
struct PublicKey {
    bytes: Box<[u8]>,
    parsed: ParsedPublicKey,
}

impl PublicKey {
    fn new(
        algorithm: &'static str,
        bytes: &[u8],
        parsed: Result<ParsedPublicKey, KeyRejected>,
    ) -> Result<Self, Error> {
        Ok(Self {
            bytes: bytes.into(),
            parsed: parsed.map_err(|_| Error::KeyRejected { algorithm })?,
        })
    }

    fn verifies(&self, message: &[u8], signature: &[u8]) -> bool {
        self.parsed.verify_sig(message, signature).is_ok()
    }
}

impl HybridVerifyingKey {
    /// A raw FIPS 204 ML-DSA-65 public key and a raw Ed25519 public key.
    pub fn new(ml_dsa_65: &[u8], ed25519: &[u8]) -> Result<Self, Error> {
        for (bytes, length, algorithm) in [
            (ml_dsa_65, ML_DSA_65_PUBLIC, "ML-DSA-65"),
            (ed25519, ED25519_PUBLIC, "Ed25519"),
        ] {
            if bytes.len() != length {
                return Err(Error::KeyRejected { algorithm });
            }
        }
        let digest = Derivation::new(Domain::SsoSigningKey)
            .fixed(ml_dsa_65)
            .fixed(ed25519)
            .finish();
        Ok(Self {
            id: KeyId::new(digest),
            ml_dsa_65: PublicKey::new(
                "ML-DSA-65",
                ml_dsa_65,
                ParsedPublicKey::new(&ML_DSA_65, ml_dsa_65),
            )?,
            ed25519: PublicKey::new("Ed25519", ed25519, ParsedPublicKey::new(&ED25519, ed25519))?,
            eddsa_interop: None,
            es256_interop: None,
        })
    }

    pub fn key_id(&self) -> KeyId {
        self.id
    }

    /// The raw ML-DSA-65 public key, 1,952 bytes.
    pub fn ml_dsa_65(&self) -> &[u8] {
        &self.ml_dsa_65.bytes
    }

    /// The raw Ed25519 public key, 32 bytes.
    pub fn ed25519(&self) -> &[u8] {
        &self.ed25519.bytes
    }

    /// Lets a separate classical key sign for this key id: a raw Ed25519 key,
    /// or an uncompressed P-256 point. Only a verifier whose policy is
    /// [`TokenPolicy::InteropAllowed`] for `alg` ever consults it.
    pub fn with_interop(mut self, alg: InteropAlg, public_key: &[u8]) -> Result<Self, Error> {
        match alg {
            InteropAlg::EdDsa if public_key == self.ed25519() => {
                return Err(Error::InteropKeyReused)
            }
            InteropAlg::EdDsa => {
                self.eddsa_interop = Some(PublicKey::new(
                    "Ed25519",
                    public_key,
                    ParsedPublicKey::new(&ED25519, public_key),
                )?);
            }
            InteropAlg::Es256 => {
                self.es256_interop = Some(PublicKey::new(
                    "ECDSA P-256",
                    public_key,
                    ParsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public_key),
                )?);
            }
        }
        Ok(self)
    }

    /// Checks the token under `policy` at `now`, for `audience`, and
    /// returns what it claims.
    pub fn verify(
        &self,
        token: &UnverifiedToken,
        policy: TokenPolicy,
        audience: &str,
        now: Timestamp,
    ) -> Result<TokenClaims, Error> {
        if token.key_id() != self.id {
            return Err(Error::UnknownKey(token.key_id()));
        }
        let verified = match (token.alg(), policy) {
            (TokenAlg::Hybrid, _) => self.verifies_both(token),
            (TokenAlg::Interop(alg), TokenPolicy::InteropAllowed(algs)) if algs.contains(&alg) => {
                let key = match alg {
                    InteropAlg::EdDsa => &self.eddsa_interop,
                    InteropAlg::Es256 => &self.es256_interop,
                };
                key.as_ref()
                    .ok_or(Error::AlgorithmRefused)?
                    .verifies(token.signed(), token.signature())
            }
            (TokenAlg::Interop(_), _) => return Err(Error::AlgorithmRefused),
        };
        if !verified {
            return Err(Error::SignatureInvalid);
        }
        let claims = TokenClaims::from_payload(token.payload())?;
        if now >= claims.expires_at {
            return Err(Error::Expired);
        }
        if *claims.audience != *audience {
            return Err(Error::AudienceRefused);
        }
        Ok(claims)
    }

    /// Refuses unless both halves of `signature` sign `message` in
    /// `domain`, as [`HybridSigningKey::sign_in_domain`] did.
    ///
    /// [`HybridSigningKey::sign_in_domain`]: crate::HybridSigningKey::sign_in_domain
    pub fn verify_in_domain(
        &self,
        domain: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), Error> {
        match self.verifies_hybrid(&super::in_domain(domain, message)?, signature) {
            true => Ok(()),
            false => Err(Error::SignatureInvalid),
        }
    }

    fn verifies_both(&self, token: &UnverifiedToken) -> bool {
        self.verifies_hybrid(token.signed(), token.signature())
    }

    /// Whether `signature` is this key's ML-DSA-65 signature of `signed`
    /// followed by its Ed25519 one. Both halves are always evaluated, and
    /// both must verify.
    pub(crate) fn verifies_hybrid(&self, signed: &[u8], signature: &[u8]) -> bool {
        let Some((ml_dsa_65, ed25519)) = signature.split_at_checked(ML_DSA_65_SIGNATURE) else {
            return false;
        };
        self.ml_dsa_65.verifies(signed, ml_dsa_65) & self.ed25519.verifies(signed, ed25519)
    }
}

impl fmt::Debug for HybridVerifyingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HybridVerifyingKey")
            .field("key_id", &self.id)
            .finish_non_exhaustive()
    }
}
