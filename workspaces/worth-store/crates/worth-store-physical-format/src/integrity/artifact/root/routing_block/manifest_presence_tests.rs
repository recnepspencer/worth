use super::*;
use crate::integrity::localization::{PhysicalByteRange, PhysicalDamageCause};
use crate::store_namespace::{ProposedStoreIdentity, StableStoreIdentity};
use crate::{
    BlobRecordKind, CurrentPhysicalRecordPlacement, DurableExtentRecordPlacement, ExtentArenaId,
    ExtentArenaRange, PersistedRecordIdentity, PhysicalExtentId, PhysicalGeneration,
    PhysicalGenerationAuthority, PhysicalRecordFormatDeclaration, PhysicalTreeIdentity,
    RootRoutingBlockScopeIdentity, SelectedRecordContentClass, SelectedRecordRouteMetadata,
};

#[test]
fn selected_absence_rejects_unknown_routes_and_drop_set_manifest_leaves() {
    let absent = leaf(SelectedRecordContentClass::Opaque);
    for class in [
        SelectedRecordContentClass::UnknownLegacy,
        SelectedRecordContentClass::Blob(BlobRecordKind::DropSetManifest),
        SelectedRecordContentClass::Blob(BlobRecordKind::DropSetManifestV2),
        SelectedRecordContentClass::Blob(BlobRecordKind::DropSetManifestV3),
    ] {
        assert_contradicted_absence(&leaf(class), &absent);
    }
}

#[test]
fn selected_absence_rejects_a_branch_with_a_possible_child() {
    let branch = |class| {
        let child = leaf(class).reference(31);
        PhysicalRootRoutingBlock::branch(9, 1, 2, 1, vec![child], 2).unwrap()
    };
    assert_contradicted_absence(
        &branch(SelectedRecordContentClass::UnknownLegacy),
        &branch(SelectedRecordContentClass::Opaque),
    );
}

fn assert_contradicted_absence(
    actual: &PhysicalRootRoutingBlock,
    absent: &PhysicalRootRoutingBlock,
) {
    let format = PhysicalRecordFormatDeclaration::builder().admit().unwrap();
    let bytes = actual.encode(format);
    let seal = durable_frame_seal(&bytes).unwrap();
    let store = StableStoreIdentity::from_published_record(
        ProposedStoreIdentity::from_nonzero_bytes([7; 16]).unwrap(),
    );
    let scope = |reference| {
        PhysicalArtifactScope::root_routing_block(
            store,
            format,
            RootRoutingBlockScopeIdentity::new(PhysicalTreeIdentity::new(9).unwrap(), reference),
            PhysicalByteRange::new(0, bytes.len() as u64).unwrap(),
        )
    };
    let artifact = UntrustedPhysicalArtifact::from_bounded_bytes(&bytes);
    let conservative = scope(actual.reference(seal));
    let claimed_absent = scope(absent.reference(seal));
    let mut scratch = Vec::with_capacity(1);
    assert!(matches!(
        validate_root_routing_block(artifact, conservative).0,
        RootRoutingBlockIntegrityValidation::Intact(_)
    ));
    assert!(matches!(
        validate_root_routing_block_borrowed(artifact, conservative, &mut scratch)
            .unwrap()
            .0,
        BorrowedRootRoutingBlockIntegrityValidation::Intact(_)
    ));
    let RootRoutingBlockIntegrityValidation::Rejected(PhysicalIntegrityRejection::Damaged(owned)) =
        validate_root_routing_block(artifact, claimed_absent).0
    else {
        panic!("owned validation must reject the contradicted scope");
    };
    let BorrowedRootRoutingBlockIntegrityValidation::Rejected(PhysicalIntegrityRejection::Damaged(
        borrowed,
    )) = validate_root_routing_block_borrowed(artifact, claimed_absent, &mut scratch)
        .unwrap()
        .0
    else {
        panic!("borrowed validation must reject the contradicted scope");
    };
    assert_eq!(owned.cause(), PhysicalDamageCause::ChildReferenceMismatch);
    assert_eq!(owned, borrowed);
    assert_eq!(owned.damaged_range().offset(), 88);
    assert_eq!(owned.damaged_range().length(), bytes.len() as u64 - 88);
}

fn leaf(class: SelectedRecordContentClass) -> PhysicalRootRoutingBlock {
    let record = PersistedRecordIdentity::new([7; 16], 1).unwrap();
    let extent = PhysicalGenerationAuthority::for_canonical_physical_format()
        .record_extent_cell(PhysicalExtentId::from_raw(1).unwrap())
        .with_extent_generation(PhysicalGeneration::from_raw(1).unwrap());
    let placement = CurrentPhysicalRecordPlacement::Extent(
        DurableExtentRecordPlacement::legacy_unknown(
            record,
            extent,
            23,
            ExtentArenaRange::new(ExtentArenaId::new(1).unwrap(), 0, 20_480).unwrap(),
        )
        .unwrap(),
    )
    .with_route_metadata(SelectedRecordRouteMetadata::primary(class).unwrap());
    PhysicalRootRoutingBlock::leaf(9, 1, 1, vec![placement], 2).unwrap()
}
