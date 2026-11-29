use crate::domain_computation::primary_graph::tests::fixture::capability::elevated::contract::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

pub fn propagation() -> ApplicationCapabilityPropagationComposition {
    ApplicationCapabilityPropagationComposition::new(
        ApplicationCapabilityDelegationRule::narrow_all_dimensions(
            ApplicationCapabilityDelegationDepth::new(2).unwrap(),
        ),
        ApplicationCapabilityDisclosureRule::permit([ApplicationCapabilityScopeGuard::requiring(
            [ApplicationCapabilityAcceptedValues::one_of(
                select_field::<_, _, _, CapabilityDisclosure, _, _>(
                    crate::domain_computation::primary_graph::tests::fixture::GrantRecords,
                    CapabilityGrant,
                    crate::domain_computation::primary_graph::tests::fixture::CapabilityFacts,
                    "CapabilityDisclosureField",
                ),
                [
                    ApplicationEncodedScalarValue::<CapabilityDisclosureBinding>::try_new(
                        CapabilityDisclosure::AccountActivity,
                    )
                    .expect("fixture capability disclosure must encode"),
                ],
            )
            .unwrap()],
        )]),
    )
}

pub fn command_propagation() -> ApplicationCapabilityPropagationComposition {
    ApplicationCapabilityPropagationComposition::new(
        ApplicationCapabilityDelegationRule::narrow_all_dimensions(
            ApplicationCapabilityDelegationDepth::new(2).unwrap(),
        ),
        ApplicationCapabilityDisclosureRule::not_applicable(),
    )
}
