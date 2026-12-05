use super::*;

mod anchor_advance;
mod cursor;
use cursor::*;
mod domain;
use domain::require_current_domain;
mod frame_coordinate;
use frame_coordinate::{read_subject_coordinate, write_subject_coordinate};
mod frame_payload;
pub use frame_payload::RedoMemberRecords;
use frame_payload::{read_frame, write_frame};
#[cfg(test)]
#[path = "codec/anchor_advance_tests.rs"]
mod anchor_advance_tests;
#[cfg(test)]
#[path = "codec/frame_payload_tests.rs"]
mod frame_payload_tests;
mod head_effect;
mod inline_page_gap;
#[cfg(test)]
#[path = "codec/inline_page_gap_tests.rs"]
mod inline_page_gap_tests;
use head_effect::{decode_head_effect, encode_head_effect};
#[cfg(test)]
#[path = "codec/head_effect_tests.rs"]
mod head_effect_tests;
mod manifest;
#[cfg(test)]
#[path = "codec/released_directory_replacement_tests.rs"]
mod released_directory_replacement_tests;
use manifest::{read_manifest, write_manifest};
mod operation;
use operation::{read_operation, write_operation};
mod placement;
use placement::{read_placement, write_placement};
mod release_head_retirement;
use release_head_retirement::{decode_terminal_head_retirement, encode_terminal_head_retirement};
#[cfg(test)]
#[path = "codec/release_head_retirement_tests.rs"]
mod release_head_retirement_tests;
mod segment_update;
use segment_update::{
    read_segment_removal, read_segment_update, write_segment_removal, write_segment_update,
};
mod sequence;
mod source_copy_publication;
use sequence::{read_bounded_sequence, read_sequence, write_sequence};
pub use source_copy_publication::*;
#[cfg(test)]
mod tests;

impl PersistedPhysicalRecoveryProjection {
    pub fn encode(&self) -> Vec<u8> {
        let mut target = Vec::new();
        self.append_encoding(&mut target, None);
        target
    }

    /// Encodes this projection inside the canonical redo member that holds
    /// `records`: an extent chunk frame repeating its record's bytes refers
    /// to them instead of carrying them twice.
    pub fn encode_in_redo_member(&self, records: RedoMemberRecords<'_>) -> Vec<u8> {
        let mut target = Vec::new();
        self.append_in_redo_member(&mut target, records);
        target
    }

    /// Appends the redo member's length-delimited projection directly into
    /// the member buffer, using projection-relative offsets for gap limits.
    pub fn append_delimited_in_redo_member(
        &self,
        target: &mut Vec<u8>,
        records: RedoMemberRecords<'_>,
    ) {
        write_delimited(target, |target| self.append_in_redo_member(target, records));
    }

    fn append_in_redo_member(&self, target: &mut Vec<u8>, records: RedoMemberRecords<'_>) {
        self.append_encoding(target, Some(records));
    }

    fn append_encoding(&self, target: &mut Vec<u8>, records: Option<RedoMemberRecords<'_>>) {
        let projection_start = target.len();
        field(target, CURRENT_RECOVERY_PROJECTION_DOMAIN);
        target.extend_from_slice(&self.source_root_generation.to_le_bytes());
        write_delimited(target, |target| self.root_state.write_to(target));
        write_sequence(target, &self.record_identities, |target, record| {
            write_record(target, *record)
        });
        match &self.payload {
            PersistedPhysicalRecoveryPayload::Frames(frames) => {
                target.push(0);
                target.extend_from_slice(&(frames.len() as u64).to_le_bytes());
                let mut used_gap_bytes = 0_usize;
                for frame in frames.iter() {
                    let encoded_prefix_bytes = target.len() - projection_start;
                    write_delimited(target, |target| {
                        write_frame(
                            target,
                            frame,
                            &self.record_identities,
                            records,
                            encoded_prefix_bytes,
                            &mut used_gap_bytes,
                        );
                    });
                }
            }
            PersistedPhysicalRecoveryPayload::SourceCopy(recipe) => {
                target.push(1);
                field(
                    target,
                    &crate::PhysicalExtentCopyRecord::Intent(recipe.intent()).encode(),
                );
                target.extend_from_slice(&recipe.intent_lsn().to_le_bytes());
                target.extend_from_slice(&recipe.intent_digest());
            }
        }
        write_sequence(target, &self.placements, write_placement);
        write_sequence(target, &self.segment_updates, write_segment_update);
        write_sequence(target, &self.segment_removals, write_segment_removal);
        write_sequence(target, &self.manifests, write_manifest);
        write_operation(target, &self.operation);
    }

    pub fn decode(
        bytes: &[u8],
        limits: PhysicalRecoveryProjectionDecodeLimits,
        format: crate::PhysicalRecordFormatDeclaration,
    ) -> Result<Self, PhysicalRecoveryProjectionDenial> {
        Self::decode_with_storage(
            bytes,
            limits,
            format,
            &mut decode_storage::UnrestrictedDecodeStorage,
        )
        .map_err(decode_storage::projection_denial)
    }

    pub fn decode_with_storage<S: PhysicalRecoveryDecodeStorage>(
        bytes: &[u8],
        limits: PhysicalRecoveryProjectionDecodeLimits,
        format: crate::PhysicalRecordFormatDeclaration,
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        Self::decode_payload(bytes, limits, Some(format), None, storage)
    }

    /// Decodes a projection encoded inside the canonical redo member that
    /// holds `records`, restoring every frame that refers to them.
    pub(crate) fn decode_in_redo_member_with_storage<S: PhysicalRecoveryDecodeStorage>(
        bytes: &[u8],
        limits: PhysicalRecoveryProjectionDecodeLimits,
        format: crate::PhysicalRecordFormatDeclaration,
        records: RedoMemberRecords<'_>,
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        Self::decode_payload(bytes, limits, Some(format), Some(records), storage)
    }

    /// Frame-only protocol owners cannot admit source-copy geometry without the
    /// bootstrap format. Reject that variant rather than inventing a default.
    pub fn decode_frames(
        bytes: &[u8],
        limits: PhysicalRecoveryProjectionDecodeLimits,
    ) -> Result<Self, PhysicalRecoveryProjectionDenial> {
        Self::decode_payload(
            bytes,
            limits,
            None,
            None,
            &mut decode_storage::UnrestrictedDecodeStorage,
        )
        .map_err(decode_storage::projection_denial)
    }

    fn decode_payload<S: PhysicalRecoveryDecodeStorage>(
        bytes: &[u8],
        limits: PhysicalRecoveryProjectionDecodeLimits,
        format: Option<crate::PhysicalRecordFormatDeclaration>,
        records: Option<RedoMemberRecords<'_>>,
        storage: &mut S,
    ) -> Result<Self, PhysicalRecoveryDecodeFailure<S::Denial>> {
        let mut cursor = Cursor::new(bytes);
        require_current_domain(cursor.field()?)?;
        let source_root_generation = cursor.u64()?;
        let root_state = PersistedPhysicalRecoveryRootState::decode_with_storage(
            cursor.field()?,
            limits.inline_allocations,
            storage,
        )?;
        let record_identities = read_sequence(
            &mut cursor,
            limits.record_identities,
            storage,
            |bytes, _| {
                let mut item = Cursor::new(bytes);
                let record = read_record(&mut item)?;
                item.end()?;
                Ok(record)
            },
        )?;
        let mut remaining_slice_bytes = records
            .map(|records| {
                records
                    .slice_budget(record_identities.len())
                    .ok_or(PhysicalRecoveryProjectionDenial::InvalidFrame)
            })
            .transpose()?
            .unwrap_or(0);
        let mut remaining_gap_bytes = inline_page_gap::gap_budget(bytes.len());
        let payload = match cursor.byte()? {
            0 => PersistedPhysicalRecoveryPayload::Frames(
                read_sequence(&mut cursor, limits.frames, storage, |bytes, storage| {
                    read_frame(
                        bytes,
                        &record_identities,
                        records,
                        &mut remaining_slice_bytes,
                        &mut remaining_gap_bytes,
                        storage,
                    )
                })?
                .into_boxed_slice(),
            ),
            1 => {
                let format = format.ok_or(PhysicalRecoveryProjectionDenial::Malformed)?;
                let crate::PhysicalExtentCopyRecord::Intent(intent) =
                    crate::PhysicalExtentCopyRecord::decode(cursor.field()?, format)
                        .map_err(|_| PhysicalRecoveryProjectionDenial::Malformed)?
                else {
                    return Err(PhysicalRecoveryProjectionDenial::Malformed.into());
                };
                let lsn = cursor.u64()?;
                let digest = cursor
                    .take(32)?
                    .try_into()
                    .map_err(|_| PhysicalRecoveryProjectionDenial::Malformed)?;
                PersistedPhysicalRecoveryPayload::SourceCopy(
                    PersistedExtentCopyRecipe::new_with_storage(intent, lsn, digest, storage)?,
                )
            }
            _ => return Err(PhysicalRecoveryProjectionDenial::Malformed.into()),
        };
        let mut remaining_entries = limits.total_entries;
        let placements = read_bounded_sequence(
            &mut cursor,
            limits.placements,
            &mut remaining_entries,
            storage,
            |bytes, _| read_placement(bytes).map_err(Into::into),
        )?;
        let segment_updates = read_bounded_sequence(
            &mut cursor,
            limits.segment_updates,
            &mut remaining_entries,
            storage,
            |bytes, _| read_segment_update(bytes).map_err(Into::into),
        )?;
        let segment_removals = read_bounded_sequence(
            &mut cursor,
            limits.segment_updates,
            &mut remaining_entries,
            storage,
            |bytes, _| read_segment_removal(bytes).map_err(Into::into),
        )?;
        let manifests = read_bounded_sequence(
            &mut cursor,
            limits.manifests,
            &mut remaining_entries,
            storage,
            read_manifest,
        )?;
        let operation = read_operation(
            &mut cursor,
            source_root_generation,
            &mut remaining_entries,
            format,
            storage,
        )?;
        cursor.end()?;
        match payload {
            PersistedPhysicalRecoveryPayload::Frames(frames) => {
                Self::new_with_operation_in_storage(
                    source_root_generation,
                    root_state,
                    record_identities,
                    frames.into_vec(),
                    placements,
                    segment_updates,
                    manifests,
                    operation,
                    segment_removals,
                    storage,
                )
            }
            PersistedPhysicalRecoveryPayload::SourceCopy(recipe) => {
                if operation != PersistedPhysicalRecoveryOperation::None {
                    return Err(PhysicalRecoveryProjectionDenial::Malformed.into());
                }
                let expected = Self::from_source_copy_with_storage(
                    source_root_generation,
                    root_state,
                    recipe,
                    storage,
                )?;
                (record_identities.as_slice() == expected.record_identities()
                    && placements.as_slice() == expected.placements()
                    && segment_updates.is_empty()
                    && segment_removals.is_empty()
                    && manifests.is_empty())
                .then_some(expected)
                .ok_or_else(|| PhysicalRecoveryProjectionDenial::Malformed.into())
            }
        }
    }
}
