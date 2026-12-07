//! Law 21: a root manifest in a retired pre-consolidation envelope is
//! refused at resident admission with a typed unsupported-store-format
//! rejection, and admission writes no byte of it.
use sha2::{Digest, Sha256};
use worth_store_physical_format::integrity::{
    validate_root_manifest, PhysicalIntegrityRejection, PhysicalIntegrityVersionAxis,
    RootManifestIntegrityValidation, UntrustedPhysicalArtifact,
};
use worth_store_physical_format::STORE_FORMAT_VERSION;

use super::super::load::ResidentAdmissionContext;
use super::super::root_manifest::project_loaded_root_manifest;
use super::support::*;
use crate::physical_runtime::ResidentAdmissionCounterCells;

/// The current root manifest re-enveloped as a retired frame: the
/// pre-consolidation magic and one of its retired root schemas.
fn retired_manifest(schema: u8) -> Vec<u8> {
    let mut bytes = manifest_bytes(7, format());
    bytes[..8].copy_from_slice(b"WRC5FRM\0");
    bytes[9] = schema;
    bytes
}

#[test]
fn a_retired_root_manifest_is_refused_typed_and_left_byte_identical() {
    let store = store(79);
    let format = format();
    for schema in [2, 3, 4, 5, 6, 7, 9, 10] {
        let bytes = retired_manifest(schema);
        let digest: [u8; 32] = Sha256::digest(&bytes).into();

        let validation = validate_root_manifest(
            UntrustedPhysicalArtifact::from_bounded_bytes(&bytes),
            scope(store, format, 7, bytes.len()),
        )
        .0;
        let RootManifestIntegrityValidation::Rejected(PhysicalIntegrityRejection::Unsupported(
            posture,
        )) = validation
        else {
            panic!("schema {schema}: a retired envelope is an unsupported store format");
        };
        assert_eq!(posture.axis(), PhysicalIntegrityVersionAxis::StoreFormat);
        assert_eq!(posture.observed(), u32::from(schema));

        let (_pool, _allocation, lease) = loaded_manifest(store, 7, &bytes);
        let counters = ResidentAdmissionCounterCells::default();
        let lifecycle = lifecycle();
        assert!(
            project_loaded_root_manifest(
                &lease,
                store,
                format,
                7,
                ResidentAdmissionContext::new(lifecycle.observation_state(), &counters),
            )
            .is_err(),
            "schema {schema}: resident admission refuses the retired root"
        );
        let context = ResidentAdmissionContext::new(lifecycle.observation_state(), &counters);
        let resident = context
            .exact_input(&lease, scope(store, format, 7, bytes.len()))
            .expect("the refused frame stays resident");
        assert_eq!(
            <[u8; 32]>::from(Sha256::digest(resident.bytes())),
            digest,
            "refusal mutates no resident byte"
        );
    }
    assert_eq!(STORE_FORMAT_VERSION, 1);
}
