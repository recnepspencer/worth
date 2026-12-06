use super::*;

fn boxed_bytes<T>(length: usize) -> Option<u64> {
    u64::try_from(length)
        .ok()?
        .checked_mul(u64::try_from(std::mem::size_of::<T>()).ok()?)
}

impl PersistedPhysicalRecoveryProjection {
    /// Heap owned by the decoded projection, excluding the inline value itself.
    pub fn owned_heap_bytes(&self) -> Option<u64> {
        let mut bytes = self.root_state.owned_heap_bytes()?;
        bytes = bytes.checked_add(boxed_bytes::<PersistedRecordIdentity>(
            self.record_identities.len(),
        )?)?;
        bytes = bytes.checked_add(boxed_bytes::<CurrentPhysicalRecordPlacement>(
            self.placements.len(),
        )?)?;
        bytes = bytes.checked_add(boxed_bytes::<RecordSegmentPageManifestEntry>(
            self.segment_updates.len(),
        )?)?;
        bytes = bytes.checked_add(boxed_bytes::<SegmentPageKey>(self.segment_removals.len())?)?;
        bytes = bytes.checked_add(boxed_bytes::<PersistedPhysicalRecoveryManifest>(
            self.manifests.len(),
        )?)?;
        bytes = self.manifests.iter().try_fold(bytes, |sum, manifest| {
            sum.checked_add(u64::try_from(manifest.bytes.len()).ok()?)
        })?;
        bytes = bytes.checked_add(boxed_bytes::<PersistedRecordIdentity>(
            self.operation.retired_records().len(),
        )?)?;
        if let Some(claim) = self.operation.release_head_tree_claim() {
            bytes = bytes.checked_add(claim.owned_heap_bytes()?)?;
        }
        match &self.payload {
            PersistedPhysicalRecoveryPayload::Frames(frames) => {
                bytes = bytes
                    .checked_add(boxed_bytes::<PersistedPhysicalRecoveryFrame>(frames.len())?)?;
                let backing =
                    u64::try_from(PersistedPhysicalRecoveryFrame::SHARED_BACKING_BYTES).ok()?;
                frames.iter().try_fold(bytes, |sum, frame| {
                    let payload = u64::try_from(frame.bytes.capacity()).ok()?;
                    sum.checked_add(backing)?.checked_add(payload)
                })
            }
            PersistedPhysicalRecoveryPayload::SourceCopy(_) => Some(bytes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retained_manifest_frame_counts_its_boxed_payload() {
        let root_state = PersistedPhysicalRecoveryRootState::new(1, 1, 2, vec![], None, None)
            .expect("root state");
        let coordinate =
            RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 1 }, 0, 4)
                .expect("coordinate");
        let projection = PersistedPhysicalRecoveryProjection {
            source_root_generation: 1,
            root_state,
            record_identities: Box::new([]),
            payload: PersistedPhysicalRecoveryPayload::Frames(Box::new([])),
            operation: PersistedPhysicalRecoveryOperation::None,
            placements: Box::new([]),
            segment_updates: Box::new([]),
            segment_removals: Box::new([]),
            manifests: vec![PersistedPhysicalRecoveryManifest {
                coordinate,
                bytes: vec![1, 2, 3, 4].into_boxed_slice(),
            }]
            .into_boxed_slice(),
        };
        assert_eq!(
            projection.owned_heap_bytes(),
            Some(std::mem::size_of::<PersistedPhysicalRecoveryManifest>() as u64 + 4)
        );
    }

    fn extent_subject_and_coord(
        length: u32,
    ) -> (PersistedPhysicalDataFrameSubject, RecordFrameCoordinate) {
        let identity = PersistedRecordIdentity::new([7; 16], 9).expect("identity");
        let extent = crate::PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(crate::PhysicalExtentId::from_raw(3).expect("extent"))
            .with_extent_generation(crate::PhysicalGeneration::from_raw(4).expect("gen"));
        let chunk = crate::ExtentChunkCoordinate::new(identity, extent, 4, 0, 1).expect("chunk");
        let coordinate =
            RecordFrameCoordinate::new(RecordArtifactFile::ExtentArena { arena: 2 }, 0, length)
                .expect("coordinate");
        (
            PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
            coordinate,
        )
    }

    #[test]
    fn retained_frame_counts_shared_backing_and_vec_capacity() {
        let root_state = PersistedPhysicalRecoveryRootState::new(1, 1, 2, vec![], None, None)
            .expect("root state");
        let (subject, coordinate) = extent_subject_and_coord(4);
        let mut raw = Vec::with_capacity(64);
        raw.extend_from_slice(&[1, 2, 3, 4]);
        let capacity = raw.capacity() as u64;
        assert!(capacity > 4);
        let frame =
            PersistedPhysicalRecoveryFrame::shared(subject, coordinate, std::sync::Arc::new(raw))
                .expect("shared frame");
        let projection = PersistedPhysicalRecoveryProjection {
            source_root_generation: 1,
            root_state,
            record_identities: Box::new([]),
            payload: PersistedPhysicalRecoveryPayload::Frames(vec![frame].into_boxed_slice()),
            operation: PersistedPhysicalRecoveryOperation::None,
            placements: Box::new([]),
            segment_updates: Box::new([]),
            segment_removals: Box::new([]),
            manifests: Box::new([]),
        };
        assert_eq!(
            projection.owned_heap_bytes(),
            Some(
                std::mem::size_of::<PersistedPhysicalRecoveryFrame>() as u64
                    + PersistedPhysicalRecoveryFrame::SHARED_BACKING_BYTES as u64
                    + capacity
            )
        );
    }

    fn encoded_single_frame_projection() -> (
        Vec<u8>,
        PhysicalRecoveryProjectionDecodeLimits,
        crate::PhysicalRecordFormatDeclaration,
    ) {
        let identity = PersistedRecordIdentity::new([7; 16], 9).expect("identity");
        let extent = crate::PhysicalGenerationAuthority::for_canonical_physical_format()
            .record_extent_cell(crate::PhysicalExtentId::from_raw(3).expect("extent"))
            .with_extent_generation(crate::PhysicalGeneration::from_raw(4).expect("gen"));
        let payload = [9u8; 32];
        let chunk = crate::ExtentChunkCoordinate::new(identity, extent, payload.len() as u64, 0, 1)
            .expect("chunk");
        let format = crate::PhysicalRecordFormatDeclaration::builder()
            .admit()
            .expect("format");
        let mut prepared = crate::prepare_extent_chunk(format, chunk, payload.len()).expect("prep");
        prepared.payload_mut().copy_from_slice(&payload);
        let sealed = prepared.seal();
        let coordinate = RecordFrameCoordinate::new(
            RecordArtifactFile::ExtentArena { arena: 2 },
            0,
            sealed.len() as u32,
        )
        .expect("coordinate");
        let range =
            crate::ExtentArenaRange::new(crate::ExtentArenaId::new(2).expect("arena"), 0, 53_248)
                .expect("range");
        let placement = crate::DurableExtentRecordPlacement::legacy_unknown(
            identity,
            extent,
            payload.len() as u64,
            range,
        )
        .expect("placement");
        let root_state = PersistedPhysicalRecoveryRootState::new(4096, 1, 32, vec![], None, None)
            .expect("root state");
        let frame = PersistedPhysicalRecoveryFrame::new(
            PersistedPhysicalDataFrameSubject::ExtentChunk(chunk),
            coordinate,
            &sealed,
        )
        .expect("frame");
        let projection = PersistedPhysicalRecoveryProjection::new(
            11,
            root_state,
            vec![identity],
            vec![frame],
            vec![CurrentPhysicalRecordPlacement::Extent(placement)],
            vec![],
            vec![],
        )
        .expect("projection");
        let limits = PhysicalRecoveryProjectionDecodeLimits {
            frames: 1,
            record_identities: 1,
            placements: 1,
            segment_updates: 0,
            manifests: 0,
            total_entries: 2,
            inline_allocations: 0,
        };
        (projection.encode(), limits, format)
    }

    #[test]
    fn joined_frame_decode_admits_shared_backing_before_payload_buffer() {
        let payload = [1u8, 2, 3, 4];
        let (subject, coordinate) = extent_subject_and_coord(payload.len() as u32);
        let backing = PersistedPhysicalRecoveryFrame::SHARED_BACKING_BYTES as u64;
        let expected = backing + payload.len() as u64;
        assert!((payload.len() as u64) < backing);

        let mut payload_only = BoundedDecodeStorage::new(payload.len() as u64);
        assert!(matches!(
            PersistedPhysicalRecoveryFrame::joined_with_storage(
                subject,
                coordinate,
                [&payload, &[]],
                0,
                &mut payload_only,
            ),
            Err(PhysicalRecoveryDecodeFailure::Allocation(
                DecodeStorageBudgetExceeded { .. }
            ))
        ));
        assert_eq!(payload_only.used_bytes(), 0);

        let mut short = BoundedDecodeStorage::new(expected - 1);
        assert!(matches!(
            PersistedPhysicalRecoveryFrame::joined_with_storage(
                subject,
                coordinate,
                [&payload, &[]],
                0,
                &mut short,
            ),
            Err(PhysicalRecoveryDecodeFailure::Allocation(
                DecodeStorageBudgetExceeded { .. }
            ))
        ));

        let mut exact = BoundedDecodeStorage::new(expected);
        let decoded = PersistedPhysicalRecoveryFrame::joined_with_storage(
            subject,
            coordinate,
            [&payload, &[]],
            0,
            &mut exact,
        )
        .expect("exact backing + payload budget admits frame");
        assert_eq!(decoded.bytes(), &payload);
        assert_eq!(exact.used_bytes(), expected);
    }

    #[test]
    fn bounded_decode_admits_exact_owned_heap_and_uniqueness_scratch() {
        let (encoded, limits, format) = encoded_single_frame_projection();
        let mut storage = BoundedDecodeStorage::new(1 << 20);
        let decoded = PersistedPhysicalRecoveryProjection::decode_with_storage(
            &encoded,
            limits,
            format,
            &mut storage,
        )
        .expect("decode under ample budget");
        let owned = decoded.owned_heap_bytes().expect("owned heap bytes");
        let scratch = std::mem::size_of::<PersistedRecordIdentity>() as u64
            + std::mem::size_of::<(PersistedPhysicalDataFrameSubject, RecordFrameCoordinate)>()
                as u64;
        let expected = owned + scratch;
        assert_eq!(storage.used_bytes(), expected);

        let mut tight = BoundedDecodeStorage::new(expected - 1);
        assert!(matches!(
            PersistedPhysicalRecoveryProjection::decode_with_storage(
                &encoded, limits, format, &mut tight,
            ),
            Err(PhysicalRecoveryDecodeFailure::Allocation(
                DecodeStorageBudgetExceeded { .. }
            ))
        ));
    }
}
