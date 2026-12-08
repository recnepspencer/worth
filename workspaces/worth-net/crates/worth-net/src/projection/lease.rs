use std::time::Duration;

use ring::signature::{self, Ed25519KeyPair, KeyPair};

const LEASE_DOMAIN: &[u8] = b"worth.net.projection.lease.v1\0";
const NONCE_BYTES: usize = 32;
const TTL_BYTES: usize = 8;
const SIGNATURE_BYTES: usize = 64;
const SIGNED_BYTES: usize = NONCE_BYTES + TTL_BYTES;

/// A signed grant to retain the projection until the request's monotonic
/// deadline. The nonce associates it with one client request and cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectionLease([u8; SIGNED_BYTES + SIGNATURE_BYTES]);

impl ProjectionLease {
    pub fn from_bytes(bytes: [u8; SIGNED_BYTES + SIGNATURE_BYTES]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; SIGNED_BYTES + SIGNATURE_BYTES] {
        &self.0
    }
}

pub struct ProjectionLeaseSigner(Ed25519KeyPair);

impl ProjectionLeaseSigner {
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, ProjectionLeaseError> {
        Ed25519KeyPair::from_pkcs8(pkcs8)
            .map(Self)
            .map_err(|_| ProjectionLeaseError::InvalidKey)
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.0
            .public_key()
            .as_ref()
            .try_into()
            .expect("Ed25519 public key size")
    }

    pub(super) fn sign_cursor(&self, message: &[u8]) -> [[u8; 32]; 2] {
        let signature = self.0.sign(message);
        let (first, second) = signature.as_ref().split_at(32);
        [first.try_into().unwrap(), second.try_into().unwrap()]
    }

    /// Issue after checking the disclosure basis for the challenged projection.
    pub fn sign(
        &self,
        challenge: [u8; NONCE_BYTES],
        ttl: Duration,
    ) -> Result<ProjectionLease, ProjectionLeaseError> {
        let ttl_ms =
            u64::try_from(ttl.as_millis()).map_err(|_| ProjectionLeaseError::InvalidTtl)?;
        if ttl_ms == 0 {
            return Err(ProjectionLeaseError::InvalidTtl);
        }
        let mut lease = [0; SIGNED_BYTES + SIGNATURE_BYTES];
        lease[..NONCE_BYTES].copy_from_slice(&challenge);
        lease[NONCE_BYTES..SIGNED_BYTES].copy_from_slice(&ttl_ms.to_be_bytes());
        let signature = self.0.sign(&signed_message(&lease[..SIGNED_BYTES]));
        lease[SIGNED_BYTES..].copy_from_slice(signature.as_ref());
        Ok(ProjectionLease(lease))
    }
}

impl serde::Serialize for ProjectionLease {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de> serde::Deserialize<'de> for ProjectionLease {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = <Vec<u8> as serde::Deserialize>::deserialize(deserializer)?;
        bytes
            .try_into()
            .map(Self)
            .map_err(|_| serde::de::Error::custom("invalid lease length"))
    }
}

pub(crate) fn verify_lease(
    lease: &ProjectionLease,
    public_key: &[u8; 32],
    challenge: &[u8; NONCE_BYTES],
) -> Result<Duration, ProjectionLeaseError> {
    if lease.0[..NONCE_BYTES] != *challenge {
        return Err(ProjectionLeaseError::InvalidChallenge);
    }
    let (payload, signature) = lease.0.split_at(SIGNED_BYTES);
    signature::UnparsedPublicKey::new(&signature::ED25519, public_key)
        .verify(&signed_message(payload), signature)
        .map_err(|_| ProjectionLeaseError::InvalidSignature)?;
    let ttl_ms = u64::from_be_bytes(payload[NONCE_BYTES..].try_into().expect("fixed TTL width"));
    if ttl_ms == 0 {
        return Err(ProjectionLeaseError::InvalidTtl);
    }
    Ok(Duration::from_millis(ttl_ms))
}

fn signed_message(payload: &[u8]) -> [u8; LEASE_DOMAIN.len() + SIGNED_BYTES] {
    let mut message = [0; LEASE_DOMAIN.len() + SIGNED_BYTES];
    message[..LEASE_DOMAIN.len()].copy_from_slice(LEASE_DOMAIN);
    message[LEASE_DOMAIN.len()..].copy_from_slice(payload);
    message
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectionLeaseError {
    InvalidKey,
    InvalidChallenge,
    InvalidSignature,
    InvalidTtl,
}
