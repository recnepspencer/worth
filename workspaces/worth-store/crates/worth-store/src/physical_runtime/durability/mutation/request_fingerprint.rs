//! The v1 physical mutation request fingerprint.
//!
//! The digest encodes the request's effect-relevant fields and its security
//! bases in canonical (ascending, unique) order. Bases already in canonical
//! order, as every production write supplies them, are hashed in place with
//! no heap allocation; any other order is sorted into a scratch copy first.
use sha2::{Digest, Sha256};
use worth_store_physical_format::store_namespace::StableStoreIdentity;
use worth_store_physical_format::{
    StoreCanonicalBasisFamily, StoreDigestEquivalenceBasis, StoreEquivalenceBasisIdentity,
    StorePhysicalMutationRequestCanonicalFields,
};

use super::request::PhysicalMutationDurabilityRequest;
use crate::physical_runtime::PhysicalDurabilityPolicyIdentity;

const DOMAIN: &str = "store.physical.mutation.request-fingerprint.v1";
const EXACT_NATIVE_BASIS: StoreEquivalenceBasisIdentity =
    StoreDigestEquivalenceBasis::exact_native_basis(
        StoreCanonicalBasisFamily::PhysicalMutationRequestFingerprint,
    )
    .identity();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalMutationRequestFingerprint {
    digest: [u8; 32],
    basis: StoreEquivalenceBasisIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalMutationOperationFamily {
    RecordAppend,
    BlobRecordAppend,
    DerivedDirectoryAppend,
    BTreeNodeAppend,
    SegmentRewrite,
    ExtentRewrite,
    TerminalHeadRetirement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PhysicalMutationRequestScope {
    family: u8,
    identity: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PhysicalMutationPayloadDigest([u8; 32]);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) struct PhysicalMutationSecurityBasis([u8; 32]);

pub(in crate::physical_runtime) struct PhysicalMutationFingerprintInput<'a> {
    pub store: StableStoreIdentity,
    pub durability_policy: PhysicalDurabilityPolicyIdentity,
    pub scope: PhysicalMutationRequestScope,
    pub payload: PhysicalMutationPayloadDigest,
    pub durability_request: PhysicalMutationDurabilityRequest,
    pub operation_family: PhysicalMutationOperationFamily,
    pub security_bases: &'a [PhysicalMutationSecurityBasis],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::physical_runtime) enum PhysicalMutationFingerprintDenial {
    MissingSecurityBasis,
    DuplicateSecurityBasis,
}

pub(super) fn reopen_exact_native_fingerprint(
    digest: [u8; 32],
) -> PhysicalMutationRequestFingerprint {
    PhysicalMutationRequestFingerprint {
        digest,
        basis: EXACT_NATIVE_BASIS,
    }
}

impl PhysicalMutationRequestFingerprint {
    pub(in crate::physical_runtime) fn derive(
        input: PhysicalMutationFingerprintInput<'_>,
    ) -> Result<Self, PhysicalMutationFingerprintDenial> {
        let fields = StorePhysicalMutationRequestCanonicalFields {
            store: input.store.bytes(),
            durability_policy: input.durability_policy.bytes(),
            scope_family: input.scope.family,
            scope_identity: input.scope.identity,
            payload: input.payload.0,
            durability_request: durability_code(input.durability_request),
            operation_family: operation_code(input.operation_family),
        };
        let bases = input.security_bases;
        if bases.is_empty() {
            return Err(PhysicalMutationFingerprintDenial::MissingSecurityBasis);
        }
        let digest = if bases.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            fingerprint_bytes(fields, bases)
        } else {
            let mut canonical = bases.to_vec();
            canonical.sort_unstable_by_key(|basis| basis.0);
            if canonical.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(PhysicalMutationFingerprintDenial::DuplicateSecurityBasis);
            }
            fingerprint_bytes(fields, &canonical)
        };
        Ok(Self {
            digest,
            basis: EXACT_NATIVE_BASIS,
        })
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.digest
    }

    pub const fn equivalence_basis(self) -> StoreEquivalenceBasisIdentity {
        self.basis
    }
}

impl PhysicalMutationRequestScope {
    pub(in crate::physical_runtime) const fn record_append(identity: [u8; 32]) -> Self {
        Self {
            family: 1,
            identity,
        }
    }
}

impl PhysicalMutationPayloadDigest {
    pub(in crate::physical_runtime) const fn from_validated_payload(digest: [u8; 32]) -> Self {
        Self(digest)
    }
}

impl PhysicalMutationSecurityBasis {
    pub(in crate::physical_runtime) const fn from_admitted_security(identity: [u8; 32]) -> Self {
        Self(identity)
    }
}

/// Hashes `security_bases`, which the caller has put in canonical order.
fn fingerprint_bytes(
    fields: StorePhysicalMutationRequestCanonicalFields,
    security_bases: &[PhysicalMutationSecurityBasis],
) -> [u8; 32] {
    let mut digest = Sha256::new();
    write_field(&mut digest, DOMAIN.as_bytes());
    write_field(&mut digest, &fields.store);
    write_field(&mut digest, &fields.durability_policy);
    write_field(&mut digest, &[fields.scope_family]);
    write_field(&mut digest, &fields.scope_identity);
    write_field(&mut digest, &fields.payload);
    write_field(&mut digest, &[fields.durability_request]);
    write_field(&mut digest, &[fields.operation_family]);
    write_field(&mut digest, &(security_bases.len() as u32).to_le_bytes());
    for basis in security_bases {
        write_field(&mut digest, &basis.0);
    }
    digest.finalize().into()
}

fn write_field(digest: &mut Sha256, bytes: &[u8]) {
    digest.update((bytes.len() as u64).to_le_bytes());
    digest.update(bytes);
}

const fn durability_code(request: PhysicalMutationDurabilityRequest) -> u8 {
    match request {
        PhysicalMutationDurabilityRequest::StoreCommitDurability => 1,
    }
}

const fn operation_code(family: PhysicalMutationOperationFamily) -> u8 {
    match family {
        PhysicalMutationOperationFamily::RecordAppend => 1,
        PhysicalMutationOperationFamily::BlobRecordAppend => 4,
        PhysicalMutationOperationFamily::DerivedDirectoryAppend => 5,
        PhysicalMutationOperationFamily::BTreeNodeAppend => 6,
        PhysicalMutationOperationFamily::SegmentRewrite => 2,
        PhysicalMutationOperationFamily::ExtentRewrite => 3,
        PhysicalMutationOperationFamily::TerminalHeadRetirement => 7,
    }
}

#[cfg(all(test, feature = "recovery-runtime-owner"))]
mod allocation_probe;
#[cfg(test)]
mod tests;
