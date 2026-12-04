use super::*;
use proptest::prelude::*;
use worth_execution::{CancellationSource, SerialMemoryBudget, SerialRequest};
use worth_foundational::facade::{
    admit_authoritative_record_aspect_state, export_portable_record_aspect_state,
    validate_aspect_value, AspectContract, AspectContractRevision, AspectIdentity, AspectKey,
    AspectValue, InternedString, ScalarAspectType,
};
use worth_proof::TransitionOutcome;

proptest! {
    #[test]
    fn current_export_quote_matches_retained_portable_image(
        length in prop_oneof![Just(0), Just(1), Just(7), Just(8), Just(15), Just(16), Just(24), Just(32), 0usize..8194],
        spare in 0usize..64,
    ) {
        let contract = AspectContract::scalar(
            AspectKey::new("current").unwrap(),
            AspectIdentity(1),
            AspectContractRevision(1),
            ScalarAspectType::String,
        );
        let mut text = String::with_capacity(length + spare);
        text.extend(std::iter::repeat_n('x', length));
        let TransitionOutcome::Success(value) = validate_aspect_value(
            &contract, AspectValue::String(InternedString::Raw(text)).into(),
        ) else { panic!("valid String aspect") };
        let TransitionOutcome::Success(state) = admit_authoritative_record_aspect_state([value])
        else { panic!("one valid aspect") };
        let state = state.into_parts().into_parts().0;
        let quote = state_wire(Some(&state), || Ok(())).unwrap() as usize;
        let exported = export_portable_record_aspect_state(
            &state, &|_: &AspectKey| Some(contract.clone()),
        ).unwrap();
        drop((state, contract));
        let owned = exported.owned_retained_bytes();
        let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
        drop(exported);
        let actual = region.change().bytes_deallocated;
        const MAX_EXACT_SLACK: usize = 0;
        prop_assert!(quote >= actual, "{quote} < {actual}");
        prop_assert!(quote <= actual + MAX_EXACT_SLACK, "{quote} > {actual}");
        prop_assert_eq!(owned, actual);
    }
}
