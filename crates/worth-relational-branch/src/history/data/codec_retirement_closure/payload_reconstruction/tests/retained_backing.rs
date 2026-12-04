use super::*;
use proptest::prelude::*;

#[derive(Default)]
struct Visited(std::collections::BTreeMap<u64, u64>);

impl FoundationalAllocationVisitor for Visited {
    fn visit(&mut self, allocation: FoundationalAllocationObservation) -> bool {
        self.0.insert(allocation.id, allocation.bytes).is_none()
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]
    #[test]
    fn codec_reconstruction_charge_covers_the_retained_state(
        length in prop_oneof![Just(0), Just(1), Just(7), Just(8), Just(15), Just(16), Just(24), Just(32), 0usize..8194],
        structured in any::<bool>(),
    ) {
        let budget = SerialMemoryBudget::new(Some(128 * 1024));
        let text = "a".repeat(length);
        let (plan, patch) = if structured {
            let plan = struct_plan();
            let patch = PublishedAuthoritativePatch::new(vec![Op::FieldLevelPatch {
                aspect_key: key(),
                aspect_identity: AspectIdentity(1),
                contract_revision: AspectContractRevision(1),
                binding: plan.executable_bindings[0].target.clone(),
                field_sets: vec![PublishedAuthoritativeFieldSet {
                    field: field("a"),
                    value: super::text(&text),
                }],
                field_clears: vec![],
            }]);
            (plan, patch)
        } else {
            let plan = scalar_plan();
            let patch = scalar_patch(&plan, super::text(&text));
            (plan, patch)
        };
        let output = run(&budget, None, &patch, &plan, true).unwrap();
        let (state, funding) = output.into_retained_parts();
        let quote = funding.bytes();
        drop((plan, patch, text, funding));
        let state = state.unwrap();
        let mut visited = Visited::default();
        state.visit_allocations(true, &mut visited);
        let observed: u64 = visited.0.values().sum();
        let region = stats_alloc::Region::new(crate::TEST_ALLOCATOR);
        drop(state);
        let actual = region.change().bytes_deallocated as u64;
        // The admitted cell and its definition can retain separate references
        // to one key; residency accounting can deduplicate those references.
        const MAX_EXACT_SLACK: u64 = 256;
        prop_assert_eq!(observed, actual);
        prop_assert!(quote >= actual, "{quote} < {actual}");
        prop_assert!(quote <= actual + MAX_EXACT_SLACK, "{quote} > {actual}");
        prop_assert_eq!(budget.charged_memory_bytes(), 0);
    }
}
