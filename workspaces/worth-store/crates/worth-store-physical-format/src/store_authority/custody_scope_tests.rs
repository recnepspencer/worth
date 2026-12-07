use sha2::{Digest, Sha256};
use worth_foundational::{
    aspects, AspectValue, ContractValidationInput, InternedString, ScalarAspectType,
};
use worth_proof::TransitionOutcome;

use crate::{
    require_current_store_authority, AdmittedStoreCustodyScope, PhysicalAuthorityBoundaryInstance,
    StoreAspectAuthorityInput, StoreAspectBoundaryFact, StoreAspectIdentity,
    StoreCurrentAuthorityWitness, StoreCustodyScope, StorePhysicalAuthorityWitness,
    StorePhysicalBoundaryWitness, ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
    ROADMAP_2_PRIMARY_PHYSICAL_BOUNDARY, ROADMAP_2_REPLAY_PHYSICAL_BOUNDARY,
};

#[test]
fn custody_fingerprints_match_the_persisted_v1_encoding() {
    for (boundary, label) in [
        (
            ROADMAP_2_PRIMARY_PHYSICAL_BOUNDARY,
            "roadmap-2.physical.primary",
        ),
        (
            ROADMAP_2_REPLAY_PHYSICAL_BOUNDARY,
            "roadmap-2.physical.replay",
        ),
    ] {
        let current = current_authority("custody.scope.pin", boundary);
        for (scope, posture) in [
            (StoreCustodyScope::ManagedRecords, [1, 1, 1, 0, 1]),
            (StoreCustodyScope::BlobChunks, [6, 1, 2, 4, 1]),
        ] {
            let admitted = AdmittedStoreCustodyScope::admit(&current, scope);
            assert_eq!(
                admitted.identity().stable_fingerprint(),
                independent_v1_fingerprint(label, posture),
                "{scope:?} under {label}"
            );
        }
    }
}

#[test]
fn custody_scope_binds_the_admitting_authority_and_boundary() {
    let current = current_authority("custody.scope.binding", ROADMAP_2_REPLAY_PHYSICAL_BOUNDARY);
    let admitted = AdmittedStoreCustodyScope::admit(&current, StoreCustodyScope::BlobChunks);

    assert_eq!(admitted.authority_identity(), current.authority_identity());
    assert_eq!(
        admitted.identity().physical_witness(),
        current.physical_witness()
    );
    assert_eq!(admitted.identity().scope(), StoreCustodyScope::BlobChunks);
}

#[test]
fn records_and_blobs_never_share_a_fingerprint() {
    let current = current_authority("custody.scope.split", ROADMAP_2_PRIMARY_PHYSICAL_BOUNDARY);
    let records = AdmittedStoreCustodyScope::admit(&current, StoreCustodyScope::ManagedRecords);
    let blobs = AdmittedStoreCustodyScope::admit(&current, StoreCustodyScope::BlobChunks);

    assert_ne!(
        records.identity().stable_fingerprint(),
        blobs.identity().stable_fingerprint()
    );
}

fn independent_v1_fingerprint(boundary_label: &str, posture: [u8; 5]) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(b"worth-store:security-scope-identity:v1");
    for text in ["Roadmap 2", "Aspect-Native Workspace Gate"] {
        digest.update((text.len() as u64).to_be_bytes());
        digest.update(text.as_bytes());
    }
    digest.update([1]);
    digest.update((boundary_label.len() as u64).to_be_bytes());
    digest.update(boundary_label.as_bytes());
    digest.update(posture);
    digest.finalize().into()
}

fn current_authority(
    identity_key: &str,
    boundary: PhysicalAuthorityBoundaryInstance,
) -> StoreCurrentAuthorityWitness {
    let witness = StorePhysicalBoundaryWitness::from_physical_authority(
        StorePhysicalAuthorityWitness::for_aspect_native_boundary_instance(
            ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
            boundary,
        )
        .expect("aspect-native authority"),
    )
    .expect("aspect-native boundary witness");
    let key = aspects()
        .vocabulary()
        .key(identity_key)
        .expect("aspect key");
    let contract = aspects()
        .contract()
        .for_key(key.clone())
        .identified_by(aspects().vocabulary().identity(1))
        .at_revision(aspects().vocabulary().revision(1))
        .scalar(ScalarAspectType::String);
    let value = match aspects()
        .validate()
        .against(&contract)
        .value(ContractValidationInput::from(AspectValue::String(
            InternedString::from("custody-authority"),
        ))) {
        TransitionOutcome::Success(value) => value,
        outcome => panic!("custody authority value must validate: {outcome:?}"),
    };
    let state = match aspects().authoritative_state().admit([value]) {
        TransitionOutcome::Success(state) => state,
        outcome => panic!("custody authority state must admit: {outcome:?}"),
    };
    let fact = StoreAspectBoundaryFact::from_admitted_state(
        StoreAspectIdentity::from_aspect_key(key),
        StoreAspectAuthorityInput::new(state, witness),
    )
    .expect("boundary fact admits its own identity");
    require_current_store_authority(fact)
}
