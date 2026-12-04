use super::*;

#[test]
fn readiness_carries_registered_output_equivalence_into_its_conditional_contract() {
    struct Comparison;
    impl domain::WorthQueryComparatorFamily for Comparison {
        const PORTABLE_IDENTITY: &'static str = "readiness.test.comparison";
    }
    let installed = installed();
    let declaration = installed.installed_declaration();
    let comparison = domain::WorthQueryOutputEquivalenceRequirement::registered::<Comparison>();
    let contract = builder(declaration)
        .field_dependency(
            declaration,
            select_field::<Model<0>, _, _, String, _, _>(Model::<0>, Node::<0>, Identity, "Key"),
            WorthQueryReadinessFieldUse::DeliveryAndEligibility,
        )
        .unwrap()
        .with_output_equivalence(comparison.clone())
        .build_typed::<(), (), ()>()
        .unwrap();
    assert_eq!(
        contract.definition().semantics().conditional_nodes[0].output_equivalence(),
        &comparison
    );
}
