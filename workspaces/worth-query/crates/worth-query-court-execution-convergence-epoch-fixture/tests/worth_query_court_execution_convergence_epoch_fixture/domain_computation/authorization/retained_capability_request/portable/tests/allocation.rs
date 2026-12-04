use proptest::prelude::*;
use std::sync::Arc;
use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{AspectMask, AspectValue, CanonicalFieldPath, FieldKey, InternedString};
use worth_query_declaration::facade::application_query::ApplicationQueryDisclosureSelector;
use worth_query_execution::court_doors_for_test::domain_computation::authorization::operation_progression::authority_validation::precondition_binding::transition::admitted_operation::capability_admission::preparation::observation::request_resolution::WorthQueryCapabilityContextKey;
use worth_query_execution::court_doors_for_test::domain_computation::authorization::retained_capability_request::{
    context::RetainedContext, use_identity::WorthQueryCapabilityUseIdentity,
    RetainedCapabilityRequestData, WorthQueryRetainedCapabilityRequest,
};
use worth_query_execution::court_doors_for_test::domain_computation::primary_graph::source_facts::allocation::SourceFactsAllocation;
use worth_relational::facade::identity::{EntityId, PartitionId};

fn check_use_backing(length: usize, spare: usize) -> Result<(), TestCaseError> {
    let budget = SerialMemoryBudget::new(Some(128 * 1024));
    let host = SerialRequest::from_memory(budget.clone(), CancellationSource::new().token(), None);
    let execution = ExecutionRequest::serial(&host);
    let allocation = SourceFactsAllocation::open(&execution).unwrap();
    let before = budget.charged_memory_bytes();

    let resource = EntityId::new(PartitionId::main(), 1, 1);
    let key: WorthQueryCapabilityContextKey = serde_json::from_value(serde_json::json!({
        "context": "k".repeat(length),
        "context_type": "t".repeat(length),
        "slot": "s",
        "slot_type": "entity",
        "entity": "subject"
    }))
    .unwrap();
    let mut action = String::with_capacity(length + spare);
    action.extend(std::iter::repeat_n('a', length));
    let data = Arc::new(RetainedCapabilityRequestData::new_for_test(
        None,
        Arc::from("r".repeat(length)),
        None,
        AspectValue::String(InternedString::Raw(action)),
        AspectValue::Bool(true),
        None,
        None,
        None,
        None,
        1,
        Arc::from("c".repeat(length)),
        Arc::from("y".repeat(length)),
        RetainedContext::Decoded(vec![(key, resource)]),
    ));
    let request =
        WorthQueryRetainedCapabilityRequest::new_for_test(None, [0; 32], resource, resource, data);
    let identity =
        WorthQueryCapabilityUseIdentity::retain_request_for_test(&request, &execution, &allocation)
            .unwrap();
    let quote = budget.charged_memory_bytes() - before;
    drop(request);
    let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
    drop(identity);
    let actual = region.change().bytes_deallocated as u64;
    const MAX_EXACT_SLACK: u64 = 0;
    prop_assert!(quote >= actual, "{quote} < {actual}");
    prop_assert!(quote <= actual + MAX_EXACT_SLACK, "{quote} > {actual}");
    drop(allocation);
    prop_assert_eq!(budget.charged_memory_bytes(), 0);
    Ok(())
}

fn check_disclosure_masks(length: usize) -> Result<(), TestCaseError> {
    // Field selectors mandate one nonempty key per mask.
    let field = "f".repeat(length.max(1));
    let path = || CanonicalFieldPath::single(FieldKey::new(field.as_str()).unwrap());
    let selector = ApplicationQueryDisclosureSelector::InternalField {
        entity: "entity".into(),
        aspect: "aspect".into(),
        projection_mask: AspectMask::new([path()]),
        diagnostic_mask: AspectMask::new([path()]),
        field,
    };
    let quote = selector.field_mask_retained_bytes().unwrap();
    let ApplicationQueryDisclosureSelector::InternalField {
        projection_mask,
        diagnostic_mask,
        ..
    } = selector
    else {
        unreachable!()
    };
    let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
    drop((projection_mask, diagnostic_mask));
    let actual = region.change().bytes_deallocated;
    const MAX_EXACT_SLACK: usize = 0;
    prop_assert!(quote >= actual, "{quote} < {actual}");
    prop_assert!(quote <= actual + MAX_EXACT_SLACK, "{quote} > {actual}");
    Ok(())
}

#[test]
fn authorization_quotes_account_for_alignment_edges() {
    for length in [0, 1, 7, 8, 15, 16, 24, 32, 8193] {
        check_use_backing(length, 19).unwrap();
        check_disclosure_masks(length).unwrap();
    }
}

proptest! {
    #[test]
    fn capability_use_quote_matches_the_owned_allocator_extent(
        length in 0usize..8194, spare in 0usize..64,
    ) {
        check_use_backing(length, spare)?;
        check_disclosure_masks(length)?;
    }
}
