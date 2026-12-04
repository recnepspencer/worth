//! A copy is a bounded regeneration recipe, never an empty frame-target record.
use super::*;
use worth_store_physical_format::{
    decode_source_copy_publication_with_storage, PersistedExtentCopyRecipe,
    PhysicalRecoveryDecodeFailure, PhysicalRecoveryDecodeStorage, PhysicalRecoveryProjectionDenial,
    SourceCopyPublicationWireDenial,
};

pub(super) use worth_store_physical_format::is_source_copy_publication as is_copy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhysicalExtentCopyAdmission {
    operation: [u8; 32],
    group: PhysicalRedoGroupBinding,
    fate: RecoveryOperationFate,
    publication_lsn: u64,
    recipe: PersistedExtentCopyRecipe,
    projection: PersistedPhysicalRecoveryProjection,
}

impl PhysicalExtentCopyAdmission {
    pub const fn operation(&self) -> [u8; 32] {
        self.operation
    }
    pub const fn group(&self) -> PhysicalRedoGroupBinding {
        self.group
    }
    pub const fn fate(&self) -> RecoveryOperationFate {
        self.fate
    }
    pub const fn publication_lsn(&self) -> u64 {
        self.publication_lsn
    }
    pub const fn recipe(&self) -> PersistedExtentCopyRecipe {
        self.recipe
    }
    pub const fn projection(&self) -> &PersistedPhysicalRecoveryProjection {
        &self.projection
    }
}

impl ImmutablePhysicalRedoPlan {
    pub fn source_copies(&self) -> &[PhysicalExtentCopyAdmission] {
        &self.source_copies
    }
}

pub(super) fn admit_with_storage<
    S: PhysicalRecoveryDecodeStorage<Denial = PhysicalRedoPlanningDenial>,
>(
    member: &PhysicalRedoMemberInput,
    format: PhysicalRecordFormatDeclaration,
    limits: PhysicalRecoveryProjectionDecodeLimits,
    storage: &mut S,
) -> Result<Option<PhysicalExtentCopyAdmission>, PhysicalRedoPlanningDenial> {
    let Some((projection, recipe)) = admit_current_source_copy_with_storage(
        member.operation(),
        member.lsn_range(),
        member.canonical_redo(),
        format,
        limits,
        storage,
    )?
    else {
        return Ok(None);
    };
    if member.fate() == RecoveryOperationFate::ProvenNoEffect {
        return Err(PhysicalRedoPlanningDenial::ProvenNoEffectHasWalAttempt);
    }
    Ok(Some(PhysicalExtentCopyAdmission {
        operation: member.operation(),
        group: member.group(),
        fate: member.fate(),
        publication_lsn: member.lsn_range().start().get(),
        recipe,
        projection,
    }))
}

/// Pure C.9 member admission. The caller must separately bind a sampled WAL
/// member to actual media and join the earlier durable copy-intent frame.
pub fn admit_current_source_copy_publication(
    operation: [u8; 32],
    range: WalLsnRange,
    canonical_redo: &[u8],
    format: PhysicalRecordFormatDeclaration,
    limits: PhysicalRecoveryProjectionDecodeLimits,
) -> Result<Option<PersistedPhysicalRecoveryProjection>, PhysicalRedoPlanningDenial> {
    let mut unrestricted = super::RedoAllocationBudget::new(u64::MAX);
    admit_current_source_copy_with_storage(
        operation,
        range,
        canonical_redo,
        format,
        limits,
        &mut unrestricted,
    )
    .map(|decoded| decoded.map(|(projection, _)| projection))
}

fn admit_current_source_copy_with_storage<
    S: PhysicalRecoveryDecodeStorage<Denial = PhysicalRedoPlanningDenial>,
>(
    operation: [u8; 32],
    range: WalLsnRange,
    canonical_redo: &[u8],
    format: PhysicalRecordFormatDeclaration,
    limits: PhysicalRecoveryProjectionDecodeLimits,
    storage: &mut S,
) -> Result<
    Option<(
        PersistedPhysicalRecoveryProjection,
        PersistedExtentCopyRecipe,
    )>,
    PhysicalRedoPlanningDenial,
> {
    decode_source_copy_publication_with_storage(
        canonical_redo,
        (range.start().get(), range.end_exclusive().get()),
        operation,
        format,
        limits,
        storage,
    )
    .map_err(|failure| {
        use SourceCopyPublicationWireDenial as Wire;
        match failure {
            Wire::MalformedMember => PhysicalRedoPlanningDenial::MalformedMember,
            Wire::LsnRangeMismatch => PhysicalRedoPlanningDenial::LsnRangeMismatch,
            Wire::InvalidRecipe => PhysicalRedoPlanningDenial::InvalidRecoveryProjection,
            Wire::Projection(PhysicalRecoveryDecodeFailure::Projection(
                PhysicalRecoveryProjectionDenial::UnsupportedVersion(version),
            )) => PhysicalRedoPlanningDenial::UnsupportedRecoveryProjectionVersion(version),
            Wire::Projection(PhysicalRecoveryDecodeFailure::Allocation(denial)) => denial,
            Wire::Projection(
                PhysicalRecoveryDecodeFailure::AllocationFailed { .. }
                | PhysicalRecoveryDecodeFailure::AllocatorExceededReservation { .. }
                | PhysicalRecoveryDecodeFailure::SizeOverflow,
            ) => PhysicalRedoPlanningDenial::CounterOverflow,
            Wire::Projection(_) => PhysicalRedoPlanningDenial::InvalidRecoveryProjection,
        }
    })
}

pub(super) fn charge(
    retained: u64,
    copy: &PhysicalExtentCopyAdmission,
    limit: u64,
) -> Result<u64, PhysicalRedoPlanningDenial> {
    // Three page-sized buffers cover source admission, final encoding and the
    // executor's owned write. Descriptor charge is independent of extent size.
    let observed = u64::from(copy.recipe.intent().maximum_frame_bytes())
        .checked_mul(3)
        .and_then(|bytes| bytes.checked_add(4096))
        .and_then(|bytes| retained.checked_add(bytes))
        .ok_or(PhysicalRedoPlanningDenial::CounterOverflow)?;
    if observed > limit {
        return Err(PhysicalRedoPlanningDenial::RecoveryMemoryLimit {
            observed,
            admitted: limit,
        });
    }
    Ok(observed)
}

#[cfg(test)]
mod tests;
