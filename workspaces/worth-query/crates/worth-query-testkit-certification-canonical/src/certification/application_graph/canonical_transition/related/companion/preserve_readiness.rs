//! Conditional readiness bound to the real existing-family producer.
pub use super::super::producer::preserve::{Input, PreserveCompanion, Producer};
pub use super::*;
use worth_query_host::facade::declaration::application_schema::fragment::select_field;

worth_query_host::facade::worth_query_conditional_node!(
    pub PreserveReadyNode in CompanionReadinessDomain,
    CompanionReadinessOperation,
    CompanionReadinessFamily => operation "canonical-companion-preserve-ready"
);

pub struct PreserveReadiness;
impl PreserveReadiness {
    pub fn conditional_binding() -> domain::WorthQueryApplicationConditionalOperationBinding<
        CanonicalSchema,
        PreserveCompanion,
        Input,
        CompanionReadinessDomain,
        CompanionReadinessOperation,
        CompanionReadinessFamily,
    > {
        domain::WorthQueryApplicationConditionalOperationBinding::declare(
            PreserveCompanion::reference(),
            operation_definition().reference(),
        )
    }
}
impl application_contribution::WorthQueryApplicationConditionalBinding<CanonicalSchema>
    for PreserveReadiness
{
    type Configuration = ();
    type Installed = ();
    type Operation = PreserveCompanion;
    const IDENTITY: &'static str = "canonical-companion.preserve.readiness.v1";
    const REQUIRED_PRODUCERS: &'static [&'static str] = &[
        <Producer as application_contribution::WorthQueryApplicationProducerBinding<
            CanonicalSchema,
        >>::IDENTITY,
    ];
    fn package_contract(
        _declaration: &worth_query_host::facade::declaration::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Result<
        application_contribution::WorthQueryApplicationConditionalPackageContract,
        worth_query_host::facade::application_contribution::WorthQueryOutputReadinessContractDenial,
    > {
        let contract = readiness_contract(_declaration)?;
        let binding = Self::conditional_binding();
        Ok(contract.into_package_contract(binding.portable().clone()))
    }
    fn install(
        _: (),
        _: &application_contribution::WorthQueryApplicationConditionalProducerAccess<
            '_,
            CanonicalSchema,
        >,
        installation: &mut worth_query_host::facade::primary_graph::WorthQueryConditionalApplicationRuntimeInstallation<CanonicalSchema>,
    ) -> Result<
        (),
        worth_query_host::facade::primary_graph::WorthQueryConditionalRuntimeInstallationDenial,
    > {
        let operation = installation
            .installed_schema()
            .installed_operation(PreserveCompanion::reference())
            .expect("preserve operation is installed");
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &Self::conditional_binding())
            .expect("preserve conditional binding is installed")
            .bind_node(PreserveReadyNode::reference())
            .expect("preserve readiness node is installed");
        let contract =
            readiness_contract(installation.installed_schema().installed_declaration()).unwrap();
        let ordinal = contract
            .delivery_ordinal(
                installation.installed_schema(),
                node.declaration(),
                select_field::<_, _, _, String, _, _>(
                    super::super::producer::preserve::CompanionModel,
                    super::super::producer::preserve::Companion,
                    super::super::producer::preserve::CompanionFacts,
                    "CompanionValueField",
                ),
            )
            .unwrap();
        installation.bind_output_readiness::<Producer, _, _, _, _, _, _>(node, ordinal)
    }
}
pub fn readiness_contract(
    declaration: &worth_query_host::facade::declaration::application_schema::ErasedApplicationSchemaDeclaration,
) -> Result<Contract, application_contribution::WorthQueryOutputReadinessContractDenial> {
    application_contribution::WorthQueryOutputReadinessContractBuilder::for_field(
        declaration,
        select_field::<_, _, _, String, _, _>(
            super::super::producer::preserve::CompanionModel,
            super::super::producer::preserve::Companion,
            super::super::producer::preserve::CompanionFacts,
            "CompanionValueField",
        ),
        domain::WorthQueryDomainOperationIdentity::new("canonical-companion-preserve-readiness", 1),
        "canonical-companion-preserve-ready",
        canonical_query(),
        domain::WorthQueryOperationProjectionRole::new("published-output").unwrap(),
        domain::WorthQueryExecutionStrategyName::new("canonical-companion-preserve-readiness")
            .unwrap(),
        "canonical-companion-preserve-readiness-v1",
    )?
    .field_dependency(
        declaration,
        select_field::<_, _, _, String, _, _>(
            super::super::producer::preserve::CompanionModel,
            super::super::producer::preserve::Companion,
            super::super::producer::preserve::CompanionFacts,
            "CompanionValueField",
        ),
        application_contribution::WorthQueryReadinessFieldUse::DeliveryAndEligibility,
    )?
    .build_typed()
}
pub fn operation_definition() -> domain::WorthQueryDomainOperationDefinition<
    CompanionReadinessDomain,
    CompanionReadinessOperation,
    CompanionReadinessFamily,
> {
    readiness_contract(CanonicalSchema::declaration().unwrap().erased())
        .unwrap()
        .definition()
        .clone()
}
