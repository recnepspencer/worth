//! Actual original-request lowerer/readmitter and concrete owner controls.
use super::super::record_aspect_patch;
use super::*;
use crate::authority::mutation::{canonical_deltas, outcomes};
use crate::contracts::identity::data::primitives::{KindId, PartitionId};
use crate::contracts::identity::data::record_ids::EntityId;
use crate::contracts::schema::data::aspect_contracts::lowered_plan::{
    AspectContractPlanCatalog, LoweredAspectContractBinding,
};
use crate::contracts::schema::data::aspect_contracts::revision::AspectContractPlanRevision;
use crate::contracts::transactions::data::aspect_field_patch::planned_single_field_locator;
use crate::contracts::transactions::data::outcomes::conflict_class::record_aspect_patch_denial::RecordAspectPatchTarget;
use proptest::prelude::*;
use std::collections::BTreeMap;
use worth_execution::{CancellationSource, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::AspectBinding;
use worth_foundational::facade::*;
pub mod legacy;
fn host(budget: &SerialMemoryBudget) -> SerialRequest {
    SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None)
}
pub mod fixture;
pub mod storage_footprint;
use fixture::*;
#[test]
fn controlled_field_lowering_preserves_original_winners_order_and_wire() {
    let source = fields();
    let plan = plan(false);
    let budget = SerialMemoryBudget::new(Some(64 * 1024));
    let host = host(&budget);
    let request = ExecutionRequest::serial(&host);
    for purpose in [
        PortablePatchReadmissionPurpose::RecordCreation,
        PortablePatchReadmissionPurpose::RecordMutation,
    ] {
        let actual = lower(
            &request,
            &source,
            purpose,
            Some(&plan),
            KindId(1),
            FieldAuthoringDomain::Entity,
        )
        .unwrap();
        let prior = legacy::lower(
            &source,
            purpose,
            Some(&plan),
            KindId(1),
            FieldAuthoringDomain::Entity,
        )
        .unwrap();
        assert_eq!(
            rmp_serde::to_vec_named(&actual.operations).unwrap(),
            rmp_serde::to_vec_named(prior.operations()).unwrap()
        );
        assert_eq!(
            rmp_serde::to_vec(&actual.operations).unwrap(),
            rmp_serde::to_vec(prior.operations()).unwrap()
        );
        assert_eq!(actual.operations[0].basis().key(), &key("z.scalar"));
    }
    let invalid = AspectFieldPatch::new(BTreeMap::from([
        (
            planned_single_field_locator(key("missing"), field("x")),
            text("first"),
        ),
        (
            AspectFieldLocator::new(
                LocatorAuthority::ReceiptBearing,
                key("z.scalar"),
                CanonicalFieldPath::new([field("x"), field("y")]).unwrap(),
            ),
            text("later"),
        ),
    ]));
    let CandidateDenial::Semantic(actual) = lower(
        &request,
        &invalid,
        PortablePatchReadmissionPurpose::RecordCreation,
        Some(&plan),
        KindId(1),
        FieldAuthoringDomain::Entity,
    )
    .err()
    .unwrap() else {
        panic!("actual semantic refusal")
    };
    assert_eq!(
        actual,
        legacy::lower(
            &invalid,
            PortablePatchReadmissionPurpose::RecordCreation,
            Some(&plan),
            KindId(1),
            FieldAuthoringDomain::Entity
        )
        .unwrap_err()
    );
    assert_eq!(budget.charged_memory_bytes(), 0);
}
#[test]
fn controlled_field_lowering_refuses_before_copy_and_preserves_typed_causes() {
    let source = fields();
    let plan = plan(false);
    let zero = SerialMemoryBudget::new(Some(0));
    let host = host(&zero);
    let request = ExecutionRequest::serial(&host);
    assert!(matches!(
        lower(
            &request,
            &source,
            PortablePatchReadmissionPurpose::RecordCreation,
            Some(&plan),
            KindId(1),
            FieldAuthoringDomain::Entity
        ),
        Err(CandidateDenial::Request(_))
    ));
    assert_eq!(zero.charged_memory_bytes(), 0);
    let wide = super::tests::plan(true);
    let source = AspectFieldPatch::from_locator(
        planned_single_field_locator(key("a.struct"), field("title")),
        text("ok"),
    );
    let limited = SerialMemoryBudget::new(Some(storage_footprint::lower_peak(&source, &wide)));
    let host = super::tests::host(&limited);
    let request = ExecutionRequest::serial(&host);
    let candidate = lower(
        &request,
        &source,
        PortablePatchReadmissionPurpose::RecordCreation,
        Some(&wide),
        KindId(1),
        FieldAuthoringDomain::Entity,
    )
    .unwrap();
    assert!(
        limited.charged_memory_bytes() > 0,
        "lowering itself was entered and admitted"
    );
    assert!(matches!(
        record_aspect_patch::readmit_candidate(
            &request,
            candidate,
            PortablePatchReadmissionPurpose::RecordCreation,
            Some(&wide),
            target()
        ),
        Err(record_aspect_patch::MutationPatchDenial::Request(_))
    ));
    assert_eq!(limited.charged_memory_bytes(), 0);
    let cancellation = CancellationSource::new();
    cancellation.cancel();
    let stopped =
        SerialRequest::from_memory(SerialMemoryBudget::new(None), cancellation.token(), None);
    assert!(matches!(
        lower(
            &ExecutionRequest::serial(&stopped),
            &source,
            PortablePatchReadmissionPurpose::RecordCreation,
            Some(&plan),
            KindId(1),
            FieldAuthoringDomain::Entity
        ),
        Err(CandidateDenial::Request(Cause::Cancelled))
    ));
}
#[test]
fn mutation_patch_retains_moved_values_through_real_consumer_and_refunds() {
    let budget = SerialMemoryBudget::new(Some(64 * 1024));
    let host = host(&budget);
    let request = ExecutionRequest::serial(&host);
    let plan = plan(false);
    let patch = record_aspect_patch::readmit_field_authoring(
        &request,
        &fields(),
        PortablePatchReadmissionPurpose::RecordCreation,
        Some(&plan),
        target(),
        FieldAuthoringDomain::Entity,
    )
    .unwrap();
    let bill = budget.charged_memory_bytes();
    assert!(bill > 0);
    let change = outcomes::RecordMutation::EntityCreated {
        entity_id: EntityId::new(PartitionId::main(), 0, 1),
        kind_id: KindId(1),
        authoritative_patch: Some(patch),
    };
    let mut catalog = AspectContractPlanCatalog::empty();
    catalog.entity_plans.insert(KindId(1), plan);
    let delta = crate::authority::mutation::mutation_delta_dispatch::canonical_delta_for_mutation(
        &change, &catalog,
    )
    .unwrap();
    assert_eq!(budget.charged_memory_bytes(), bill);
    let outcomes::RecordMutation::EntityCreated {
        authoritative_patch: Some(patch),
        ..
    } = change
    else {
        panic!("actual produced owner")
    };
    let independent =
        canonical_deltas::authoritative_patch_with_delta_supplements(&delta, patch).unwrap();
    assert!(!independent.is_empty());
    assert_eq!(budget.charged_memory_bytes(),0,"the real consumer destroyed its original input; independent projection copies have their separate contract");
    eprintln!(
        "target layouts FoundationPatch={} MutationAspectPatch={} RecordMutation={}",
        std::mem::size_of::<AuthoritativeRecordAspectPatch>(),
        std::mem::size_of::<outcomes::MutationAspectPatch>(),
        std::mem::size_of::<outcomes::RecordMutation>()
    );
}
#[test]
fn controlled_field_lowering_releases_scratch_before_retaining_small_patch() {
    let (source, plan, struct_fields) = copy_footprint_inputs();
    let peak = storage_footprint::full_peak(&source, &plan)
        .max(storage_footprint::full_peak(&struct_fields, &plan));
    let budget = SerialMemoryBudget::new(Some(peak));
    let host = host(&budget);
    let request = ExecutionRequest::serial(&host);
    let patch = record_aspect_patch::readmit_field_authoring(
        &request,
        &source,
        PortablePatchReadmissionPurpose::RecordCreation,
        Some(&plan),
        target(),
        FieldAuthoringDomain::Entity,
    )
    .unwrap();
    let (_, value) = patch.as_patch().whole_aspect_sets().next().unwrap();
    let independent =
        (std::mem::size_of::<ContractValidatedAspectValue>() + value.owned_retained_bytes()) as u64;
    assert_eq!(budget.charged_memory_bytes(), independent);
    assert!(
        independent - (plan.executable_bindings[0].contract.owned_retained_bytes() as u64) < 1024,
        "only the shared definition is large; discarded/source scalar backing is not copied"
    );
    assert_eq!(
        value.view(),
        ContractValidatedAspectValueView::Scalar(&text("ok"))
    );
    drop(patch);
    assert_eq!(budget.charged_memory_bytes(), 0);

    let output = record_aspect_patch::readmit_field_authoring(
        &request,
        &struct_fields,
        PortablePatchReadmissionPurpose::RecordCreation,
        Some(&plan),
        target(),
        FieldAuthoringDomain::Entity,
    )
    .unwrap();
    assert!(
        budget.charged_memory_bytes()
            - (plan.executable_bindings[1].contract.owned_retained_bytes() as u64)
            < 2048,
        "tree/cell output stays small beyond its shared definition"
    );
    drop(output);
    assert_eq!(budget.charged_memory_bytes(), 0);

    // The actual relation-prefix copier must ignore the original Vec capacity.
    let mut operations = Vec::with_capacity(1024);
    operations.push(PortableAspectPatchOperation::SetWhole {
        basis: PortableAspectContractBasis::from_contract(&plan.executable_bindings[0].contract),
        value: ContractValidationInput::Scalar(text("ok")),
    });
    let original = PortableRecordAspectPatch::new(operations);
    assert!(original.owned_retained_bytes() > 4096);
    let copied = FieldCandidate::copy_portable(&request, &original).unwrap();
    assert_eq!(
        rmp_serde::to_vec(&copied.operations).unwrap(),
        rmp_serde::to_vec(original.operations()).unwrap()
    );
    drop(copied);
    assert_eq!(budget.charged_memory_bytes(), 0);
}

#[test]
fn portable_entity_intent_copy_funds_patch_and_clear_key_backing() {
    use crate::contracts::transactions::data::intents::ApplyEntityAspectPatchIntent;

    let budget = SerialMemoryBudget::new(Some(64 * 1024));
    let host = host(&budget);
    let request = ExecutionRequest::serial(&host);
    let basis = PortableAspectContractBasis::new(
        key("a.struct"),
        AspectIdentity(2),
        AspectContractRevision(1),
    );
    let title = field("title");
    for operation in [
        PortableAspectPatchOperation::ClearWhole {
            basis: basis.clone(),
        },
        PortableAspectPatchOperation::PatchFields {
            basis,
            selected_fields: vec![title.clone()],
            field_sets: vec![PortableAspectFieldSet::new(title, text("replacement"))],
            field_clears: vec![],
        },
    ] {
        let intent = ApplyEntityAspectPatchIntent::new(
            EntityId::new(PartitionId::main(), 0, 1),
            PortableRecordAspectPatch::new([operation]),
        );
        let copied = FieldCandidate::copy_portable(&request, &intent.aspect_patch).unwrap();
        assert_eq!(copied.operations(), intent.aspect_patch.operations());
        let FieldCandidate {
            operations,
            funding,
        } = copied;
        let retained_patch = PortableRecordAspectPatch::new(operations);
        assert!(budget.charged_memory_bytes() as usize >= retained_patch.owned_retained_bytes());
        drop(retained_patch);
        drop(funding);
        assert_eq!(budget.charged_memory_bytes(), 0);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn structured_creations_and_updates_fund_the_lowered_candidate(
        length in prop_oneof![Just(0), Just(1), Just(7), Just(8), Just(15), Just(16), Just(24), Just(32), 0usize..8194],
        creation in any::<bool>(),
    ) {
        let budget = SerialMemoryBudget::new(Some(128 * 1024));
        let host = host(&budget);
        let request = ExecutionRequest::serial(&host);
        let plan = plan(false);
        let fields = AspectFieldPatch::new(BTreeMap::from([(
            planned_single_field_locator(key("a.struct"), field("title")),
            text(&"x".repeat(length)),
        )]));
        let purpose = if creation {
            PortablePatchReadmissionPurpose::RecordCreation
        } else {
            PortablePatchReadmissionPurpose::RecordMutation
        };
        let FieldCandidate { operations, funding } = lower(
            &request, &fields, purpose, Some(&plan), KindId(1), FieldAuthoringDomain::Entity,
        ).unwrap();
        let quote = funding.as_ref().unwrap().bytes() as usize;
        drop((fields, plan, funding));
        prop_assert_eq!(operations.len(), 1);
        let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
        drop(operations);
        let actual = region.change().bytes_deallocated;
        // Updates keep the selected-field and set holders for the same text.
        const MAX_EXACT_SLACK: usize = 64;
        prop_assert!(quote >= actual, "{quote} < {actual}");
        prop_assert!(quote <= actual + MAX_EXACT_SLACK, "{quote} > {actual}");
        prop_assert_eq!(budget.charged_memory_bytes(), 0);
    }
}
