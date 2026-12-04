use super::*;
use crate::PhysicalRecordFormatDeclaration;

const DOMAIN: &[u8] = b"store.physical.extent-copy-publication.v1";

#[derive(Debug)]
pub enum SourceCopyPublicationWireDenial<D> {
    MalformedMember,
    LsnRangeMismatch,
    Projection(PhysicalRecoveryDecodeFailure<D>),
    InvalidRecipe,
}

pub fn encode_source_copy_publication(
    publication_lsn: u64,
    projection: &PersistedPhysicalRecoveryProjection,
) -> Vec<u8> {
    let mut encoded = Vec::new();
    field(&mut encoded, DOMAIN);
    encoded.extend_from_slice(&publication_lsn.to_le_bytes());
    field(&mut encoded, &projection.encode());
    encoded
}

pub fn is_source_copy_publication(bytes: &[u8]) -> bool {
    Cursor::new(bytes)
        .field()
        .is_ok_and(|domain| domain == DOMAIN)
}

pub fn decode_source_copy_publication(
    bytes: &[u8],
    lsn: (u64, u64),
    operation: [u8; 32],
    format: PhysicalRecordFormatDeclaration,
) -> Option<(
    PersistedPhysicalRecoveryProjection,
    PersistedExtentCopyRecipe,
)> {
    let limits = PhysicalRecoveryProjectionDecodeLimits {
        record_identities: 1,
        placements: 1,
        total_entries: 1,
        frames: 0,
        segment_updates: 0,
        manifests: 0,
        inline_allocations: 0,
    };
    decode_source_copy_publication_with_storage(
        bytes,
        lsn,
        operation,
        format,
        limits,
        &mut decode_storage::UnrestrictedDecodeStorage,
    )
    .ok()
    .flatten()
}

/// Decodes the exact source-copy WAL member without granting replay authority.
pub fn decode_source_copy_publication_with_storage<S: PhysicalRecoveryDecodeStorage>(
    bytes: &[u8],
    lsn: (u64, u64),
    operation: [u8; 32],
    format: PhysicalRecordFormatDeclaration,
    limits: PhysicalRecoveryProjectionDecodeLimits,
    storage: &mut S,
) -> Result<
    Option<(
        PersistedPhysicalRecoveryProjection,
        PersistedExtentCopyRecipe,
    )>,
    SourceCopyPublicationWireDenial<S::Denial>,
> {
    use SourceCopyPublicationWireDenial as Denial;
    let mut cursor = Cursor::new(bytes);
    if cursor.field().ok() != Some(DOMAIN) {
        return Ok(None);
    }
    let publication_lsn = cursor.u64().map_err(|_| Denial::MalformedMember)?;
    if publication_lsn == 0
        || publication_lsn != lsn.0
        || publication_lsn.checked_add(1) != Some(lsn.1)
    {
        return Err(Denial::LsnRangeMismatch);
    }
    let encoded = cursor.field().map_err(|_| Denial::MalformedMember)?;
    cursor.end().map_err(|_| Denial::MalformedMember)?;
    let copy_limits = PhysicalRecoveryProjectionDecodeLimits {
        frames: 0,
        record_identities: limits.record_identities.min(1),
        placements: limits.placements.min(1),
        segment_updates: 0,
        manifests: 0,
        total_entries: limits.total_entries.min(1),
        inline_allocations: 0,
    };
    let projection = PersistedPhysicalRecoveryProjection::decode_with_storage(
        encoded,
        copy_limits,
        format,
        storage,
    )
    .map_err(Denial::Projection)?;
    let recipe = match *projection.payload() {
        PersistedPhysicalRecoveryPayload::SourceCopy(recipe) => recipe,
        PersistedPhysicalRecoveryPayload::Frames(_) => return Err(Denial::InvalidRecipe),
    };
    let root = projection.root_state();
    if recipe.intent().operation() != operation
        || recipe.intent_lsn() >= publication_lsn
        || !root.inline_allocations().is_empty()
        || root.last_inline_record().is_some()
        || root.last_inline_segment().is_some()
    {
        return Err(Denial::InvalidRecipe);
    }
    Ok(Some((projection, recipe)))
}
