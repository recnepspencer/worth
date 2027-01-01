//! The lease a worker carries back. It binds the home, its recovery epoch,
//! the branch, effect and claim generation, the job, the acting principal, the
//! purpose and the expiry, and is signed by ML-DSA-65 and Ed25519 together.
//! Only [`JobHost::verify`](crate::JobHost::verify) turns its bytes into a
//! [`JobLeaseToken`]; nothing builds one from its parts.
use std::fmt;

use worth_query_decl::{EntityId, PurposeId, Timestamp, WorthBinaryValue};
use worth_query_host::{BranchId, HomeId};
use worth_query_ops::RecoveryEpoch;
use worth_sso::{HybridSigningKey, HybridVerifyingKey};
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

use crate::{Error, JobId};

/// Separates a lease's signature from every other use of the key.
const LEASE_DOMAIN: &[u8] = b"worth.jobs.lease.v2\0";

#[derive(WorthBinaryValue)]
#[worth(name = "worth.jobs.lease_claims")]
struct Claims {
    home: [u8; 16],
    epoch: u32,
    origin: u64,
    effect: u64,
    generation: u64,
    job: [u8; 32],
    agent: [u8; 16],
    purpose: u32,
    destination: u64,
    operation: u64,
    expires_at: Timestamp,
    family: Option<crate::FamilyLimits>,
}

#[derive(WorthBinaryValue)]
#[worth(name = "worth.jobs.signed_lease")]
struct Signed {
    claims: RawBytes,
    signature: RawBytes,
}

/// A lease as it travels to and from a worker. Nothing in it is trusted
/// until a host verifies it.
#[derive(Clone, Eq, PartialEq)]
pub struct SignedJobLease(Box<[u8]>);

// Display metadata only, read from the response to a successful renewal.
// This path cannot construct a verified token or authorize a request.
pub(crate) fn renewal_deadline(bytes: &[u8]) -> Result<Timestamp, Error> {
    let signed: Signed = decode_admitted(bytes, DecodeBudget::STORED)?;
    Ok(decode_admitted::<Claims>(signed.claims.as_bytes(), DecodeBudget::STORED)?.expires_at)
}

impl SignedJobLease {
    /// Bytes as received.
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for SignedJobLease {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedJobLease")
            .field("bytes", &self.0.len())
            .finish()
    }
}

/// A lease whose signature, home and recovery epoch a host verified. It
/// cannot be built, copied or cloned, so each admission spends one.
pub struct JobLeaseToken {
    issuer: worth_sso::KeyId,
    home: HomeId,
    epoch: RecoveryEpoch,
    origin: BranchId,
    effect: u64,
    generation: u64,
    job: JobId,
    agent: EntityId,
    purpose: PurposeId,
    kind: (u64, u64),
    expires_at: Timestamp,
    family: Option<crate::FamilyLimits>,
}

impl JobLeaseToken {
    pub fn job(&self) -> JobId {
        self.job
    }

    /// The claim generation of the attempt the lease was issued to.
    pub fn attempt(&self) -> u64 {
        self.generation
    }

    pub fn origin(&self) -> BranchId {
        self.origin
    }

    pub fn effect(&self) -> u64 {
        self.effect
    }

    pub fn agent(&self) -> EntityId {
        self.agent
    }

    pub fn purpose(&self) -> PurposeId {
        self.purpose
    }

    /// The authenticated logical payload bounds, preserved across renewal.
    pub fn family_limits(&self) -> Option<crate::FamilyLimits> {
        self.family
    }

    pub fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    pub fn home(&self) -> HomeId {
        self.home
    }

    pub fn recovery_epoch(&self) -> RecoveryEpoch {
        self.epoch
    }

    /// The `(destination, operation)` of the job's kind.
    pub(crate) fn kind(&self) -> (u64, u64) {
        self.kind
    }

    pub(crate) fn issued_by(&self, key: &HybridVerifyingKey) -> bool {
        self.issuer == key.key_id()
    }

    pub(crate) fn require_generation(&self, generation: u64) -> Result<(), Error> {
        (self.generation == generation)
            .then_some(())
            .ok_or(Error::StaleAttempt)
    }

    /// The lease `lease`, once both halves of `key`'s signature verify and
    /// it names `home` at `epoch`. Every refusal reads alike.
    pub(crate) fn verify(
        lease: &SignedJobLease,
        key: &HybridVerifyingKey,
        home: HomeId,
        epoch: RecoveryEpoch,
    ) -> Result<Self, Error> {
        let refused = |_| Error::LeaseRefused;
        let signed =
            decode_admitted::<Signed>(lease.as_bytes(), DecodeBudget::STORED).map_err(refused)?;
        key.verify_in_domain(
            LEASE_DOMAIN,
            signed.claims.as_bytes(),
            signed.signature.as_bytes(),
        )
        .map_err(|_| Error::LeaseRefused)?;
        let claims = decode_admitted::<Claims>(signed.claims.as_bytes(), DecodeBudget::STORED)
            .map_err(refused)?;
        if claims.home != home.to_bytes() || claims.epoch != epoch.get() {
            return Err(Error::LeaseRefused);
        }
        Ok(Self {
            issuer: key.key_id(),
            home,
            epoch,
            origin: BranchId::new(claims.origin),
            effect: claims.effect,
            generation: claims.generation,
            job: JobId::from_bytes(claims.job),
            agent: EntityId::from_le_bytes(claims.agent),
            purpose: PurposeId::new(claims.purpose),
            kind: (claims.destination, claims.operation),
            expires_at: claims.expires_at,
            family: claims.family,
        })
    }
}

impl fmt::Debug for JobLeaseToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobLeaseToken")
            .field("job", &self.job)
            .field("attempt", &self.generation)
            .field("effect", &self.effect)
            .finish_non_exhaustive()
    }
}

/// What one issued attempt's lease binds, before it is signed.
pub(crate) struct LeaseTerms {
    pub home: HomeId,
    pub epoch: RecoveryEpoch,
    pub origin: BranchId,
    pub effect: u64,
    pub generation: u64,
    pub job: JobId,
    pub agent: EntityId,
    pub purpose: PurposeId,
    pub kind: (u64, u64),
    pub expires_at: Timestamp,
    pub family: Option<crate::FamilyLimits>,
}

impl LeaseTerms {
    /// Signs the lease of one issued attempt.
    pub(crate) fn sign(&self, key: &HybridSigningKey) -> Result<SignedJobLease, Error> {
        let claims = encode_column(&Claims {
            home: self.home.to_bytes(),
            epoch: self.epoch.get(),
            origin: self.origin.get(),
            effect: self.effect,
            generation: self.generation,
            job: self.job.to_bytes(),
            agent: self.agent.to_le_bytes(),
            purpose: self.purpose.get(),
            destination: self.kind.0,
            operation: self.kind.1,
            expires_at: self.expires_at,
            family: self.family,
        })?
        .into_vec();
        let signature = key.sign_in_domain(LEASE_DOMAIN, &claims)?;
        let signed = Signed {
            claims: RawBytes::try_new(claims)?,
            signature: RawBytes::try_new(signature)?,
        };
        Ok(SignedJobLease(encode_column(&signed)?.into_vec().into()))
    }
}
