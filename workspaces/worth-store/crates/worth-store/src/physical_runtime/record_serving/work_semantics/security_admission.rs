use worth_proof::TransitionOutcome;
use worth_store_physical_format::{
    StoreAspectAuthorityInput, StoreAspectBoundaryFact, StorePhysicalBoundaryWitness,
};
use worth_store_security::{
    StoreAuthenticityRequirement, StoreAuthorityBoundSecurityScopeReceipt, StoreCustodyPosture,
    StoreKeyScope, StoreKeyVersionPosture, StoreSecurityScopeAdmissionExpectation,
    StoreSecurityScopeAdmissionRequest, StoreTenantScope,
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

pub(super) fn read_security_admission(
    witness: StorePhysicalBoundaryWitness,
) -> StoreAuthorityBoundSecurityScopeReceipt {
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
    admit_record_security_scope(&authority_fact)
}

/// The Store-internal security scope every built-in record effect runs in.
pub(in crate::physical_runtime) fn admit_record_security_scope(
    authority_fact: &StoreAspectBoundaryFact,
) -> StoreAuthorityBoundSecurityScopeReceipt {
    let current =
        worth_store_physical_format::require_current_store_authority(authority_fact.clone());
    let authenticity = StoreAuthenticityRequirement::not_required();
    let expectation = StoreSecurityScopeAdmissionExpectation::new(
        StoreKeyScope::StoreManagedRoot,
        StoreTenantScope::StoreInternal,
        authenticity,
        StoreCustodyPosture::InternalStoreCustody,
    );
    let request = StoreSecurityScopeAdmissionRequest::new(
        &current,
        StoreKeyScope::StoreManagedRoot,
        StoreKeyVersionPosture::Current,
        StoreTenantScope::StoreInternal,
        authenticity,
        StoreCustodyPosture::InternalStoreCustody,
        expectation,
    );
    match worth_store_security::admit_store_security_scope(request) {
        TransitionOutcome::Success(scope) => scope.authority_bound_receipt(),
        outcome => panic!("built-in record security scope must admit: {outcome:?}"),
    }
}
