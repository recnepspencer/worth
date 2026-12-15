//! Workload identities: workers, webhook ingress, plugins and services
//! that act as principals of their own. A workload proves itself with an
//! asymmetric credential alone, a hybrid verifying key or a PQ-mTLS
//! certificate, so nothing it registers is a secret the home could leak.
use crate::{
    claims::{MAX_ACCESS_TTL, MAX_WORKLOAD_NAME},
    Error, HybridVerifyingKey,
};
use aws_lc_rs::digest::{digest, SHA256};
use std::time::Duration;
use worth_query_host::{PrincipalId, PurposeId};

/// What a workload is, which decides what the identity home grants it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkloadKind {
    /// A background worker.
    Worker,
    /// An endpoint that receives webhooks.
    WebhookIngress,
    /// A plugin acting for an application.
    Plugin,
    /// Another home's service. It may also follow the identity home's
    /// revocation watermark.
    Service,
}

impl WorkloadKind {
    pub(crate) const fn code(self) -> u8 {
        match self {
            Self::Worker => 0,
            Self::WebhookIngress => 1,
            Self::Plugin => 2,
            Self::Service => 3,
        }
    }
}

/// The SHA-256 of a certificate's DER encoding.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CertFingerprint([u8; 32]);

impl CertFingerprint {
    /// The fingerprint of the leaf certificate `der`.
    pub fn of(der: &[u8]) -> Self {
        let mut bytes = [0; 32];
        bytes.copy_from_slice(digest(&SHA256, der).as_ref());
        Self(bytes)
    }

    /// A fingerprint published elsewhere, as its 32 digest bytes.
    pub const fn from_sha256(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn to_bytes(self) -> [u8; 32] {
        self.0
    }
}

/// How a workload proves it is itself. Both are public keys or their
/// digests; a shared secret is not a credential.
#[derive(Clone, Debug)]
pub enum WorkloadCredential {
    /// Signs RFC 7523 client assertions for `client_credentials`.
    HybridKey(HybridVerifyingKey),
    /// Presents this certificate over PQ-mTLS to the identity home's
    /// network service.
    MtlsCertificate(CertFingerprint),
}

impl From<HybridVerifyingKey> for WorkloadCredential {
    fn from(key: HybridVerifyingKey) -> Self {
        Self::HybridKey(key)
    }
}

impl From<CertFingerprint> for WorkloadCredential {
    fn from(fingerprint: CertFingerprint) -> Self {
        Self::MtlsCertificate(fingerprint)
    }
}

/// A workload to register: its name, kind, credential, the one purpose
/// its tokens act for, the service they are for, and how long each lives.
#[derive(Clone, Debug)]
pub struct WorkloadSpec {
    pub(crate) name: Box<str>,
    pub(crate) kind: WorkloadKind,
    pub(crate) credential: WorkloadCredential,
    pub(crate) purpose: PurposeId,
    pub(crate) audience: Box<str>,
    pub(crate) max_token_ttl: Duration,
}

impl WorkloadSpec {
    /// `name` is 1 to 64 bytes of lowercase letters, digits, `.`, `_` and
    /// `-`; `audience` 1 to 128 bytes; `max_token_ttl` at least 1µs and
    /// at most [`MAX_ACCESS_TTL`].
    pub fn new(
        name: &str,
        kind: WorkloadKind,
        credential: impl Into<WorkloadCredential>,
        purpose: PurposeId,
        audience: &str,
        max_token_ttl: Duration,
    ) -> Result<Self, Error> {
        let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b);
        let named = !name.is_empty() && name.len() <= MAX_WORKLOAD_NAME;
        let served = !audience.is_empty() && audience.len() <= 128;
        let lived = !max_token_ttl.is_zero() && max_token_ttl <= MAX_ACCESS_TTL;
        if !named || !name.bytes().all(allowed) || !served || !lived {
            return Err(Error::WorkloadRefused);
        }
        Ok(Self {
            name: name.into(),
            kind,
            credential: credential.into(),
            purpose,
            audience: audience.into(),
            max_token_ttl,
        })
    }
}

/// A registered workload.
// v2-guard: plain-data
#[derive(Clone, Debug)]
pub struct WorkloadRegistration {
    pub name: Box<str>,
    pub kind: WorkloadKind,
    /// `worth:workload:<name>`: its key in every home's directory.
    pub principal_key: Box<[u8]>,
    /// Its principal in the identity home's directory.
    pub principal: PrincipalId,
    pub purpose: PurposeId,
}

/// The directory key of workload `name`.
pub(crate) fn principal_key(name: &str) -> Box<[u8]> {
    format!("worth:workload:{name}").into_bytes().into()
}
