use super::*;

pub(in crate::physical_runtime) fn assert_actual_lifecycle_denial_maps_without_damage(
    denial: ResidentIntegrityAdmissionDenial,
) {
    let inline = classify_inline_integrity(denial);
    let extent = classify_extent_integrity(denial);
    assert_eq!(inline, CleanInlineAdmissionDenial::RuntimeReleased);
    assert_eq!(extent, CleanExtentAdmissionDenial::RuntimeReleased);
    assert!(inline.preserves_resident_bytes());
    assert!(extent.preserves_resident_bytes());
    assert_eq!(
        inline.read_denial(),
        crate::physical_runtime::record_serving::RecordReadDenial::PhysicalWork(
            crate::physical_runtime::record_serving::RecordReadWorkDenial::RuntimeReleased
        )
    );
    assert_eq!(
        extent.read_denial(),
        crate::physical_runtime::record_serving::RecordReadDenial::PhysicalWork(
            crate::physical_runtime::record_serving::RecordReadWorkDenial::RuntimeReleased
        )
    );
    assert_eq!(
        extent.stream_failure_kind(),
        crate::physical_runtime::record_serving::RecordStreamFailureKind::RuntimeReleased
    );
}

#[test]
fn proof_lifetime_denials_are_unavailable_without_accusing_resident_bytes() {
    for denial in [
        ResidentIntegrityAdmissionDenial::SourceIncarnationMismatch,
        ResidentIntegrityAdmissionDenial::RetainedRecordInvalidated,
        ResidentIntegrityAdmissionDenial::RetainedRecordChanged,
    ] {
        let inline = classify_inline_integrity(denial);
        let extent = classify_extent_integrity(denial);
        assert_eq!(inline, CleanInlineAdmissionDenial::Unavailable);
        assert_eq!(extent, CleanExtentAdmissionDenial::Unavailable);
        assert!(inline.preserves_resident_bytes());
        assert!(extent.preserves_resident_bytes());
        assert_eq!(
            inline.read_denial(),
            crate::physical_runtime::record_serving::RecordReadDenial::ArtifactUnavailable
        );
        assert_eq!(
            extent.read_denial(),
            crate::physical_runtime::record_serving::RecordReadDenial::ArtifactUnavailable
        );
        assert_eq!(
            extent.stream_failure_kind(),
            crate::physical_runtime::record_serving::RecordStreamFailureKind::ArtifactUnavailable
        );
        assert!(denial.preserves_resident_bytes());
        assert_eq!(denial.residency_unavailability(), None);
    }
}

#[test]
fn validated_damage_and_unsupported_format_remain_distinct() {
    use worth_store_physical_format::integrity::{
        PhysicalBlastRadius, PhysicalByteRange, PhysicalDamageCause, PhysicalDamageLocalization,
        PhysicalIntegrityRejection, PhysicalIntegrityVersionAxis,
        UnsupportedPhysicalIntegrityVersion,
    };

    let scope = fixture_scope();
    let range = PhysicalByteRange::new(0, 64).unwrap();
    let damaged = ResidentIntegrityAdmissionDenial::Validation(
        PhysicalIntegrityRejection::Damaged(PhysicalDamageLocalization::new(
            scope,
            PhysicalDamageCause::ChecksumMismatch,
            range,
            None,
            PhysicalBlastRadius::CanonicalFrame,
        )),
    );
    let unsupported = ResidentIntegrityAdmissionDenial::Validation(
        PhysicalIntegrityRejection::Unsupported(UnsupportedPhysicalIntegrityVersion::new(
            scope,
            PhysicalIntegrityVersionAxis::PhysicalFormat,
            99,
        )),
    );

    assert_eq!(
        classify_inline_integrity(damaged),
        CleanInlineAdmissionDenial::Damaged
    );
    assert_eq!(
        classify_extent_integrity(damaged),
        CleanExtentAdmissionDenial::FrameChecksumDamaged
    );
    assert_eq!(
        classify_inline_integrity(unsupported),
        CleanInlineAdmissionDenial::Format
    );
    assert_eq!(
        classify_extent_integrity(unsupported),
        CleanExtentAdmissionDenial::Format
    );
    assert_eq!(
        classify_inline_integrity(damaged).read_denial(),
        crate::physical_runtime::record_serving::RecordReadDenial::ArtifactDamaged
    );
    assert_eq!(
        classify_extent_integrity(unsupported).stream_failure_kind(),
        crate::physical_runtime::record_serving::RecordStreamFailureKind::FormatMismatch
    );
}

#[test]
fn selected_chunk_identity_and_projection_mismatches_are_not_local_crc_damage() {
    use worth_store_physical_format::integrity::{
        ExtentChunkProjectionDenial, PhysicalBlastRadius, PhysicalByteRange, PhysicalDamageCause,
        PhysicalDamageLocalization, PhysicalFormatField, PhysicalIntegrityRejection,
    };

    let scope = fixture_scope();
    let identity = ResidentIntegrityAdmissionDenial::Validation(
        PhysicalIntegrityRejection::Damaged(PhysicalDamageLocalization::new(
            scope,
            PhysicalDamageCause::ArtifactIdentityMismatch,
            PhysicalByteRange::new(48, 24).unwrap(),
            Some(PhysicalFormatField::RecordIdentity),
            PhysicalBlastRadius::CompleteArtifact,
        )),
    );
    assert_eq!(
        classify_extent_integrity(identity),
        CleanExtentAdmissionDenial::Damaged
    );
    for denial in [
        ExtentChunkProjectionDenial::InputIncarnationMismatch,
        ExtentChunkProjectionDenial::RecordIdentityMismatch,
        ExtentChunkProjectionDenial::ExtentIdentityMismatch,
        ExtentChunkProjectionDenial::LogicalLengthMismatch,
        ExtentChunkProjectionDenial::LogicalOffsetMismatch,
        ExtentChunkProjectionDenial::ChunkOrdinalMismatch,
    ] {
        assert_eq!(
            classify_extent_projection(denial),
            CleanExtentAdmissionDenial::Damaged,
        );
    }
}

#[test]
fn frame_generation_change_preserves_the_exact_residency_form() {
    let denial = ResidentIntegrityAdmissionDenial::FrameGenerationChanged;
    let expected =
        crate::physical_runtime::cache::staging::PhysicalResidencyDenial::FrameNotResident;
    let inline = classify_inline_integrity(denial);
    let extent = classify_extent_integrity(denial);

    assert_eq!(inline, CleanInlineAdmissionDenial::Residency(expected));
    assert_eq!(extent, CleanExtentAdmissionDenial::Residency(expected));
    assert!(inline.preserves_resident_bytes());
    assert!(extent.preserves_resident_bytes());
    assert_eq!(
        extent.stream_failure_kind(),
        crate::physical_runtime::record_serving::RecordStreamFailureKind::ResidencyUnavailable(
            expected.into()
        )
    );
}

fn fixture_scope() -> worth_store_physical_format::integrity::PhysicalArtifactScope {
    use worth_store_physical_format::store_namespace::{
        ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
    };

    let store = StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([87; 16]).unwrap(),
    )
    .published_identity();
    let format = worth_store_physical_format::PhysicalRecordFormatDeclaration::builder()
        .admit()
        .unwrap();
    worth_store_physical_format::integrity::PhysicalArtifactScope::root_manifest(
        store,
        format,
        1,
        worth_store_physical_format::integrity::PhysicalByteRange::new(0, 64).unwrap(),
    )
    .unwrap()
}
