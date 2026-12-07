//! The Store-owned custody scope one physical effect or blob runs under.
//!
//! A custody scope is bound to the current Store authority that admitted it.
//! Its stable fingerprint is persisted inside blob declarations and record
//! request fingerprints, so the derivation is part of the current wire format:
//! its domain separator and byte layout must not change before the Store
//! Format v1 cutover.

use sha2::{Digest, Sha256};

use crate::{
    PhysicalAuthorityScope, StoreCurrentAuthorityIdentity, StoreCurrentAuthorityWitness,
    StorePhysicalBoundaryWitness,
};

const CUSTODY_SCOPE_FINGERPRINT_DOMAIN: &[u8] = b"worth-store:security-scope-identity:v1";

/// What a custody scope holds in Store custody.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreCustodyScope {
    /// Store-managed root records: every built-in record effect.
    ManagedRecords,
    /// Blob chunks ingested and read behind one admitted blob scope.
    BlobChunks,
}

/// One custody scope bound to a physical boundary.
///
/// The identity is a comparison and binding value: it names a scope but
/// grants nothing. Authority-bound scopes are [`AdmittedStoreCustodyScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreCustodyScopeIdentity {
    physical_witness: StorePhysicalBoundaryWitness,
    scope: StoreCustodyScope,
}

/// A custody scope admitted by one current Store authority.
///
/// Only a [`StoreCurrentAuthorityWitness`] can mint this value, so the scope's
/// physical boundary is always the authority's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmittedStoreCustodyScope {
    authority_identity: StoreCurrentAuthorityIdentity,
    identity: StoreCustodyScopeIdentity,
}

impl AdmittedStoreCustodyScope {
    pub fn admit(current: &StoreCurrentAuthorityWitness, scope: StoreCustodyScope) -> Self {
        Self {
            authority_identity: current.authority_identity(),
            identity: StoreCustodyScopeIdentity::new(current.physical_witness(), scope),
        }
    }

    pub const fn authority_identity(self) -> StoreCurrentAuthorityIdentity {
        self.authority_identity
    }

    pub const fn identity(self) -> StoreCustodyScopeIdentity {
        self.identity
    }
}

impl StoreCustodyScopeIdentity {
    pub const fn new(
        physical_witness: StorePhysicalBoundaryWitness,
        scope: StoreCustodyScope,
    ) -> Self {
        Self {
            physical_witness,
            scope,
        }
    }

    pub const fn physical_witness(self) -> StorePhysicalBoundaryWitness {
        self.physical_witness
    }

    pub const fn scope(self) -> StoreCustodyScope {
        self.scope
    }

    /// The persisted fingerprint of this scope.
    pub fn stable_fingerprint(self) -> [u8; 32] {
        let authority = self.physical_witness.authority();
        let mut digest = Sha256::new();
        digest.update(CUSTODY_SCOPE_FINGERPRINT_DOMAIN);
        update_text(&mut digest, authority.roadmap_scope().roadmap());
        update_text(&mut digest, authority.roadmap_scope().sequence());
        digest.update([physical_authority_scope_code(authority.authority_scope())]);
        update_text(&mut digest, authority.boundary_instance().label());
        digest.update(custody_posture_bytes(self.scope));
        digest.finalize().into()
    }
}

fn update_text(digest: &mut Sha256, value: &str) {
    digest.update((value.len() as u64).to_be_bytes());
    digest.update(value.as_bytes());
}

const fn physical_authority_scope_code(scope: PhysicalAuthorityScope) -> u8 {
    match scope {
        PhysicalAuthorityScope::AspectNativeBoundaryVocabulary => 1,
        PhysicalAuthorityScope::PhysicalFoundationVocabulary => 2,
        PhysicalAuthorityScope::PhysicalEvidenceExport => 3,
        PhysicalAuthorityScope::PhysicalSubstrateReadiness => 4,
    }
}

/// The five persisted posture bytes each scope has always hashed: key scope,
/// key version, tenant scope, authenticity requirement and custody posture.
const fn custody_posture_bytes(scope: StoreCustodyScope) -> [u8; 5] {
    match scope {
        StoreCustodyScope::ManagedRecords => [1, 1, 1, 0, 1],
        StoreCustodyScope::BlobChunks => [6, 1, 2, 4, 1],
    }
}
