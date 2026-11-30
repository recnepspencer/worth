mod occurrences;
mod spatial_box;

use std::ops::Bound::Included;
use worth_execution::ExecutionRequest;
use worth_relational::facade::indexes::{
    AugmentedIndexDenial, AugmentedTreeFault, RelationalAugmentedIndex, TextPrefixDomain,
    TextPrefixKey,
};
use worth_testkit_relational::shared_relational_certification_test_execution_policy::serial_request;

#[test]
fn duplicate_slots_refuse_the_entire_native_build() {
    let serial = serial_request();
    let request = ExecutionRequest::serial(&serial);
    let entry = TextPrefixKey {
        slot: 3,
        text: Some("apple"),
    };
    let result = RelationalAugmentedIndex::build(
        TextPrefixDomain::ExactUtf8,
        [entry; 2].into_iter(),
        request,
    );
    assert!(matches!(
        result,
        Err(AugmentedIndexDenial::Tree(
            AugmentedTreeFault::DuplicateSlot
        ))
    ));
    assert_eq!(serial.memory().unwrap().charged_memory_bytes(), 0);
}

#[test]
fn stock_text_ranges_use_normalized_order_with_stable_ties() {
    let serial = serial_request();
    let request = ExecutionRequest::serial(&serial);
    let keys = [
        TextPrefixKey {
            slot: 3,
            text: Some("apple"),
        },
        TextPrefixKey {
            slot: 4,
            text: None,
        },
        TextPrefixKey {
            slot: 1,
            text: Some("Beta"),
        },
        TextPrefixKey {
            slot: 2,
            text: Some("APPLE"),
        },
    ];
    let index = RelationalAugmentedIndex::build(
        TextPrefixDomain::AsciiCaseInsensitive,
        keys.into_iter(),
        request,
    )
    .unwrap();
    request
        .run_native_with_checkpoint(|context| {
            let work = context.work_loan(&request).unwrap();
            assert_eq!(
                index.root_summary(&work).unwrap(),
                Some(Some(["APPLE", "Beta"]))
            );
            assert_eq!(
                index
                    .summary((Included(keys[3]), Included(keys[0])), &work)
                    .unwrap(),
                Some(Some(["APPLE", "apple"]))
            );
            assert_eq!(index.summary(..=keys[1], &work).unwrap(), Some(None));
        })
        .unwrap();
}
