use worth_proof::TransitionOutcome;
use worth_store_physical_format::{
    AdmittedStoreCustodyScope, StoreAspectAuthorityInput, StoreAspectBoundaryFact,
    StoreCustodyScope, StorePhysicalBoundaryWitness,
};

use super::{contract, validated_value};

pub(in crate::physical_runtime) fn physical_witness() -> StorePhysicalBoundaryWitness {
    let authority =
        worth_store_physical_format::StorePhysicalAuthorityWitness::for_aspect_native_boundary(
            worth_store_physical_format::ROADMAP_2_ASPECT_NATIVE_GATE_SCOPE,
        )
        .expect("record work is inside the aspect-native roadmap gate");
    StorePhysicalBoundaryWitness::from_physical_authority(authority)
        .expect("record work uses aspect-native physical authority")
}

pub(super) fn read_custody_admission(
    witness: StorePhysicalBoundaryWitness,
) -> AdmittedStoreCustodyScope {
    let (contract, identity, _) = contract("store.physical.record.root-read-basis", 1_301, witness);
    let value = validated_value(&contract, "record-root-read-admitted");
    let state = match worth_foundational::aspects()
        .authoritative_state()
        .admit([value])
    {
        TransitionOutcome::Success(state) => state,
        outcome => panic!("built-in record aspect state must admit: {outcome:?}"),
    };
    let authority_fact = StoreAspectBoundaryFact::from_admitted_state(
        identity,
        StoreAspectAuthorityInput::new(state, witness),
    )
    .expect("built-in record state contains exactly its declared identity");
    admit_record_custody_scope(&authority_fact)
}

/// The Store-managed record custody scope every built-in record effect runs in.
pub(in crate::physical_runtime) fn admit_record_custody_scope(
    authority_fact: &StoreAspectBoundaryFact,
) -> AdmittedStoreCustodyScope {
    let current =
        worth_store_physical_format::require_current_store_authority(authority_fact.clone());
    AdmittedStoreCustodyScope::admit(&current, StoreCustodyScope::ManagedRecords)
}
