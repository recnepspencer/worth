//! Grant-bounded decoding of one authenticated WAL publication member.

use super::*;

pub(super) fn decode_metadata(
    redo: &[u8],
    range: WalLsnRange,
    format: PhysicalRecordFormatDeclaration,
    available_bytes: u64,
) -> Result<(ReopenedPublicationMemberMetadata, bool, RedoPayload), PhysicalWalOpenFailure> {
    let mut body = redo;
    let domain = field(&mut body)?;
    // The format decoder holds at most the input-sized record, frame and
    // manifest payload copies plus bounded, fixed-size entry vectors. Divide
    // the remaining recovery grant across the nine simultaneously possible
    // entry families, with both Vec and boxed conversion space. Every decoder
    // entry count is constrained below.
    let encoded_bytes = redo.len() as u64;
    let payload_copies = encoded_bytes
        .checked_mul(4)
        .ok_or(PhysicalWalOpenFailure::CounterOverflow)?;
    let entry_size = [
        std::mem::size_of::<worth_store_physical_format::CanonicalRedoWireRecord>(),
        std::mem::size_of::<worth_store_physical_format::CanonicalRedoTarget>(),
        std::mem::size_of::<worth_store_physical_format::PersistedPhysicalRecoveryFrame>(),
        std::mem::size_of::<worth_store_physical_format::PersistedPhysicalRecoveryManifest>(),
        std::mem::size_of::<worth_store_physical_format::PersistedRecordIdentity>(),
        std::mem::size_of::<worth_store_physical_format::CurrentPhysicalRecordPlacement>(),
        std::mem::size_of::<worth_store_physical_format::RecordSegmentPageManifestEntry>(),
        std::mem::size_of::<worth_store_physical_format::PersistedInlineSegmentAllocation>(),
        std::mem::size_of::<usize>(),
    ]
    .into_iter()
    .max()
    .unwrap() as u64;
    let entry_envelope = entry_size
        .checked_mul(18)
        .ok_or(PhysicalWalOpenFailure::CounterOverflow)?;
    let available_entries = available_bytes.saturating_sub(payload_copies) / entry_envelope;
    let bounded = available_entries.min(encoded_bytes);
    // Rewrite v2 is a fixed descriptor with no decoded entry vectors or
    // candidate payload copy; only the retained roster member is charged.
    if bounded == 0 && domain != REWRITE_REDO_DOMAIN {
        return Err(PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
            admitted: available_bytes,
            required: payload_copies
                .checked_add(entry_envelope)
                .ok_or(PhysicalWalOpenFailure::CounterOverflow)?,
        });
    }
    let limits = PhysicalRecoveryProjectionDecodeLimits {
        frames: bounded,
        record_identities: bounded,
        placements: bounded,
        segment_updates: bounded,
        manifests: bounded,
        total_entries: bounded.saturating_mul(3),
        inline_allocations: bounded,
    };
    let mut storage = BoundedDecodeStorage::new(available_bytes);
    let (
        source_root_generation,
        successor_manifest_capacity,
        inserted_records,
        released_drop,
        projection,
    ) = if domain == CANONICAL_REDO_V3_DOMAIN {
        let (records, projection) = decode_canonical_redo_v3_with_storage(
            redo,
            range.start().get(),
            range.end_exclusive().get(),
            bounded,
            limits,
            format,
            &mut storage,
        )
        .map_err(|failure| match failure {
            PhysicalRecoveryDecodeFailure::Allocation(exceeded) => {
                PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                    admitted: exceeded.admitted,
                    required: exceeded.required,
                }
            }
            PhysicalRecoveryDecodeFailure::AllocationFailed { .. } => {
                PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                    admitted: available_bytes,
                    required: storage.used_bytes(),
                }
            }
            PhysicalRecoveryDecodeFailure::AllocatorExceededReservation {
                requested,
                actual,
            } => PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                admitted: available_bytes,
                required: storage
                    .used_bytes()
                    .saturating_sub(requested)
                    .saturating_add(actual),
            },
            PhysicalRecoveryDecodeFailure::SizeOverflow => PhysicalWalOpenFailure::CounterOverflow,
            PhysicalRecoveryDecodeFailure::Canonical(
                worth_store_physical_format::CanonicalRedoWireDenial::TargetLimit { .. }
                | worth_store_physical_format::CanonicalRedoWireDenial::ProjectionEntryLimit,
            )
            | PhysicalRecoveryDecodeFailure::Projection(
                worth_store_physical_format::PhysicalRecoveryProjectionDenial::EntryLimit,
            ) => PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                admitted: available_bytes,
                required: payload_copies
                    .saturating_add(entry_envelope.saturating_mul(bounded.saturating_add(1))),
            },
            PhysicalRecoveryDecodeFailure::Canonical(
                worth_store_physical_format::CanonicalRedoWireDenial::UnsupportedRecoveryProjectionVersion(version),
            )
            | PhysicalRecoveryDecodeFailure::Projection(
                worth_store_physical_format::PhysicalRecoveryProjectionDenial::UnsupportedVersion(
                    version,
                ),
            ) => PhysicalWalOpenFailure::UnsupportedRecoveryProjectionVersion(version),
            _ => PhysicalWalOpenFailure::MemberPayloadRejected,
        })?;
        let drop = decode_drop(records, projection.operation())?;
        (
            projection.source_root_generation(),
            Some(projection.root_state().successor_manifest_capacity()),
            projection.record_identities().len() as u64,
            matches!(
                projection.operation(),
                PersistedPhysicalRecoveryOperation::RecordsDropped {
                    head_effect: Some(_),
                    ..
                }
            ),
            RedoPayload::Projection { projection, drop },
        )
    } else if domain == REWRITE_REDO_DOMAIN {
        // This is a fixed-size descriptor; candidate_bytes is a physical
        // work bound, not a decoder allocation charged to this grant.
        let rewrite = PhysicalRewriteRedo::decode(redo, u64::MAX)
            .map_err(|_| PhysicalWalOpenFailure::MemberPayloadRejected)?;
        if range.end_exclusive().get()
            != range
                .start()
                .get()
                .checked_add(1)
                .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?
            || rewrite.page_lsn() != range.start().get()
            || rewrite.resulting_root_generation()
                != rewrite
                    .source_root_generation()
                    .checked_add(1)
                    .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?
        {
            return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
        }
        (
            rewrite.source_root_generation(),
            None,
            0,
            false,
            RedoPayload::Rewrite(rewrite),
        )
    } else if domain == COPY_PUBLICATION_DOMAIN {
        let lsn = take_u64(&mut body)?;
        let encoded = field(&mut body)?;
        if lsn != range.start().get()
            || range.end_exclusive().get()
                != lsn
                    .checked_add(1)
                    .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?
            || !body.is_empty()
        {
            return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
        }
        let copy_limits = PhysicalRecoveryProjectionDecodeLimits {
            frames: 0,
            ..limits
        };
        let projection = PersistedPhysicalRecoveryProjection::decode_with_storage(
            encoded,
            copy_limits,
            format,
            &mut storage,
        )
        .map_err(|failure| match failure {
            PhysicalRecoveryDecodeFailure::Allocation(exceeded) => {
                PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                    admitted: exceeded.admitted,
                    required: exceeded.required,
                }
            }
            PhysicalRecoveryDecodeFailure::AllocationFailed { .. } => {
                PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                    admitted: available_bytes,
                    required: storage.used_bytes(),
                }
            }
            PhysicalRecoveryDecodeFailure::AllocatorExceededReservation { requested, actual } => {
                PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                    admitted: available_bytes,
                    required: storage
                        .used_bytes()
                        .saturating_sub(requested)
                        .saturating_add(actual),
                }
            }
            PhysicalRecoveryDecodeFailure::SizeOverflow => PhysicalWalOpenFailure::CounterOverflow,
            PhysicalRecoveryDecodeFailure::Projection(
                worth_store_physical_format::PhysicalRecoveryProjectionDenial::EntryLimit,
            ) => PhysicalWalOpenFailure::ReopenAllocationLimitExceeded {
                admitted: available_bytes,
                required: payload_copies
                    .saturating_add(entry_envelope.saturating_mul(bounded.saturating_add(1))),
            },
            PhysicalRecoveryDecodeFailure::Projection(
                worth_store_physical_format::PhysicalRecoveryProjectionDenial::UnsupportedVersion(
                    version,
                ),
            ) => PhysicalWalOpenFailure::UnsupportedRecoveryProjectionVersion(version),
            _ => PhysicalWalOpenFailure::MemberPayloadRejected,
        })?;
        if !matches!(
            projection.payload(),
            worth_store_physical_format::PersistedPhysicalRecoveryPayload::SourceCopy(_)
        ) {
            return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
        }
        (
            projection.source_root_generation(),
            Some(projection.root_state().successor_manifest_capacity()),
            0,
            false,
            RedoPayload::Projection {
                projection,
                drop: None,
            },
        )
    } else {
        return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
    };
    Ok((
        ReopenedPublicationMemberMetadata {
            source_root_generation,
            successor_manifest_capacity,
            inserted_records,
        },
        released_drop,
        projection,
    ))
}

fn decode_drop(
    records: Box<[worth_store_physical_format::CanonicalRedoWireRecord]>,
    operation: &PersistedPhysicalRecoveryOperation,
) -> Result<
    Option<Box<crate::physical_runtime::recovery::replay_wal::DropRedo>>,
    PhysicalWalOpenFailure,
> {
    use crate::physical_runtime::recovery::replay_wal::DropRedo;
    use worth_store_physical_format::{decode_blob_record, BlobRecordV1};
    let PersistedPhysicalRecoveryOperation::RecordsDropped {
        binding,
        head_effect,
        ..
    } = operation
    else {
        return Ok(None);
    };
    let (_, _, _, bytes) = records
        .into_iter()
        .next()
        .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?
        .into_parts();
    if <[u8; 32]>::from(Sha256::digest(&bytes)) != binding.record_payload_sha256() {
        return Err(PhysicalWalOpenFailure::MemberPayloadRejected);
    }
    let drop = match decode_blob_record(&bytes) {
        Ok(BlobRecordV1::ReclaimDescriptor(value)) if head_effect.is_none() => {
            DropRedo::Failed(value)
        }
        Ok(BlobRecordV1::ReclaimDescriptorV3(value)) if head_effect.is_some() => {
            DropRedo::Released(value)
        }
        _ => return Err(PhysicalWalOpenFailure::MemberPayloadRejected),
    };
    Ok(Some(Box::new(drop)))
}

fn take_u64(bytes: &mut &[u8]) -> Result<u64, PhysicalWalOpenFailure> {
    let (head, tail) = bytes
        .split_at_checked(8)
        .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?;
    *bytes = tail;
    Ok(u64::from_le_bytes(head.try_into().unwrap()))
}

pub(super) fn field<'a>(bytes: &mut &'a [u8]) -> Result<&'a [u8], PhysicalWalOpenFailure> {
    let count = usize::try_from(take_u64(bytes)?)
        .map_err(|_| PhysicalWalOpenFailure::MemberPayloadRejected)?;
    let (head, tail) = bytes
        .split_at_checked(count)
        .ok_or(PhysicalWalOpenFailure::MemberPayloadRejected)?;
    *bytes = tail;
    Ok(head)
}

impl PublicationRoster {
    pub(in super::super) fn has_released_drop(&self, cutoff: Option<u64>) -> bool {
        self.members.iter().any(|member| {
            member.released_drop && cutoff.is_none_or(|lsn| member.range.start().get() >= lsn)
        })
    }
}
