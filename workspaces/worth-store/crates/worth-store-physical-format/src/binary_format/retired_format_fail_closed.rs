//! Law 21 golden refusal: every artifact family in a retired
//! pre-consolidation envelope is refused by its decoder with the typed
//! unsupported-store-format denial, and no refusal writes a byte.
use sha2::{Digest, Sha256};

use crate::integrity::{
    validate_root_manifest, validate_wal_frame, PhysicalArtifactScope, PhysicalByteRange,
    PhysicalIntegrityRejection, PhysicalIntegrityVersionAxis, RootManifestIntegrityValidation,
    UntrustedPhysicalArtifact, WalFrameIntegrityValidation,
};
use crate::store_namespace::{
    ProposedStoreIdentity, StoreNamespaceIdentityRecord, StoreNamespaceVersion,
};
use crate::wal_frame::{encode_wal_frame_v1, WalFrameV1EncodeRequest};
use crate::{
    encode_data_frame_page_lsn, encode_inline_page, inspect_inline_page, DurableFrameDenial,
    DurableFrameKind, DurableFreeSpaceManifestHeader, DurablePhysicalRootManifest,
    InlinePageDenial, PhysicalGeneration, PhysicalGenerationAuthority, PhysicalPageId,
    PhysicalPageLsn, PhysicalRecordFormatDeclaration, PhysicalSegmentId, RootManifestDenial,
    WalSegmentIdentity, STORE_FORMAT_VERSION,
};

const RETIRED_MAGIC: &[u8; 8] = b"WRC5FRM\0";

fn format() -> PhysicalRecordFormatDeclaration {
    PhysicalRecordFormatDeclaration::builder()
        .admit()
        .expect("canonical format")
}

fn retire(mut bytes: Vec<u8>, schema: u8) -> Vec<u8> {
    bytes[..8].copy_from_slice(RETIRED_MAGIC);
    bytes[9] = schema;
    bytes
}

fn retired_denial(schema: u8) -> DurableFrameDenial {
    DurableFrameDenial::UnsupportedStoreFormatVersion {
        found: schema,
        supported: STORE_FORMAT_VERSION,
    }
}

fn sha(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[test]
fn retired_root_manifests_are_refused_typed_by_decode_and_integrity_validation() {
    let current = DurablePhysicalRootManifest::builder(5, 9, 2, 43)
        .admit()
        .expect("root")
        .encode(format());
    let store = StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([3; 16]).unwrap(),
    )
    .published_identity();
    for schema in [2, 3, 4, 5, 6, 7, 9, 10] {
        let retired = retire(current.clone(), schema);
        let before = sha(&retired);
        assert_eq!(
            DurablePhysicalRootManifest::decode(&retired, u16::MAX),
            Err(RootManifestDenial::Frame(retired_denial(schema)))
        );
        let scope = PhysicalArtifactScope::root_manifest(
            store,
            format(),
            5,
            PhysicalByteRange::new(0, retired.len() as u64).unwrap(),
        )
        .unwrap();
        let RootManifestIntegrityValidation::Rejected(PhysicalIntegrityRejection::Unsupported(
            posture,
        )) = validate_root_manifest(
            UntrustedPhysicalArtifact::from_bounded_bytes(&retired),
            scope,
        )
        .0
        else {
            panic!("schema {schema}: retired root must be an unsupported store format");
        };
        assert_eq!(posture.axis(), PhysicalIntegrityVersionAxis::StoreFormat);
        assert_eq!(sha(&retired), before);
    }
}

#[test]
fn retired_data_and_free_space_frames_are_refused_typed_and_left_unwritten() {
    let page = PhysicalGenerationAuthority::for_canonical_physical_format()
        .page_cell(
            PhysicalSegmentId::from_raw(1).unwrap(),
            PhysicalPageId::from_raw(1).unwrap(),
        )
        .with_page_generation(PhysicalGeneration::from_raw(1).unwrap());
    let mut retired_page = retire(encode_inline_page(format(), page, &[]).unwrap(), 2);
    let before = sha(&retired_page);
    assert_eq!(
        inspect_inline_page(format(), &retired_page).map(|_| ()),
        Err(InlinePageDenial::Frame(retired_denial(2)))
    );
    assert_eq!(
        encode_data_frame_page_lsn(
            &mut retired_page,
            DurableFrameKind::InlinePage,
            PhysicalPageLsn::new(9)
        ),
        Err(retired_denial(2))
    );
    assert_eq!(sha(&retired_page), before, "a refused stamp writes no byte");

    let header =
        DurableFreeSpaceManifestHeader::new(2, 71, 4, 4, 0, 1, 1, 1, 1, 65536, 4096, 1, None)
            .unwrap()
            .encode(format());
    let retired_header = retire(header, 9);
    let before = sha(&retired_header);
    assert_eq!(
        DurableFreeSpaceManifestHeader::decode(&retired_header, u16::MAX).map(|_| ()),
        Err(crate::FreeSpaceRoutingDenial::Frame(retired_denial(9)))
    );
    assert_eq!(sha(&retired_header), before);
}

#[test]
fn a_retired_wal_frame_is_an_unsupported_store_format_to_integrity_validation() {
    let mut retired = encode_wal_frame_v1(
        WalFrameV1EncodeRequest::new(3, 2, 10, 12, b"member", &[7; 40]).unwrap(),
    );
    retired[..8].copy_from_slice(b"WORTHWAL");
    let before = sha(&retired);
    let store = StoreNamespaceIdentityRecord::new(
        StoreNamespaceVersion::CURRENT,
        ProposedStoreIdentity::from_nonzero_bytes([3; 16]).unwrap(),
    )
    .published_identity();
    let scope = PhysicalArtifactScope::wal_frame(
        store,
        WalSegmentIdentity::new(3, 2).unwrap(),
        PhysicalByteRange::new(0, retired.len() as u64).unwrap(),
    );
    let WalFrameIntegrityValidation::Rejected(PhysicalIntegrityRejection::Unsupported(posture)) =
        validate_wal_frame(
            UntrustedPhysicalArtifact::from_bounded_bytes(&retired),
            scope,
        )
        .0
    else {
        panic!("a retired WAL envelope must be an unsupported store format");
    };
    assert_eq!(posture.axis(), PhysicalIntegrityVersionAxis::StoreFormat);
    assert_eq!(posture.observed(), 1);
    assert_eq!(sha(&retired), before, "refusal writes no byte");
}
