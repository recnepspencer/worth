use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlternateReadinessDomain;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlternateReadinessOperation;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AlternateReadinessFamily;

worth_query_host::facade::worth_query_conditional_node!(
    pub AlternatePlanarReadyNode in AlternateReadinessDomain, AlternateReadinessOperation,
    AlternateReadinessFamily => operation "alternate-planar-output-ready"
);

pub struct AlternatePlanarReadiness<Schema>(PhantomData<fn() -> Schema>);

impl<Schema: TopologySchemaBinding> AlternatePlanarReadiness<Schema> {
    fn conditional_binding(
        definition: &domain::WorthQueryDomainOperationDefinition<
            AlternateReadinessDomain,
            AlternateReadinessOperation,
            AlternateReadinessFamily,
        >,
    ) -> domain::WorthQueryApplicationConditionalOperationBinding<
        Schema,
        PublishAlternatePlanarOutput,
        AlternatePlanarOutput,
        AlternateReadinessDomain,
        AlternateReadinessOperation,
        AlternateReadinessFamily,
    > {
        domain::WorthQueryApplicationConditionalOperationBinding::declare(
            PublishAlternatePlanarOutput::reference::<Schema>(),
            definition.reference(),
        )
    }
}

impl<Schema: TopologySchemaBinding> application_contribution::WorthQueryApplicationConditionalBinding<Schema>
    for AlternatePlanarReadiness<Schema>
{
    type Configuration = ();
    type Installed = ();
    type Operation = PublishAlternatePlanarOutput;

    const IDENTITY: &'static str = "worth.query.certification.alternate-planar-output-readiness.v1";
    const REQUIRED_PRODUCERS: &'static [&'static str] = &["worth.query.certification.alternate-planar-producer.v1"];

    fn package_contract(
        declaration: &worth_query_host::facade::declaration::application_schema::ErasedApplicationSchemaDeclaration,
    ) -> Result<
        application_contribution::WorthQueryApplicationConditionalPackageContract,
        worth_query_host::facade::application_contribution::WorthQueryOutputReadinessContractDenial,
    > {
        let contract = operation_contract(declaration)?;
        let binding = Self::conditional_binding(contract.definition());
        Ok(contract.into_package_contract(binding.portable().clone()))
    }

    fn install(
        _: (),
        _: &application_contribution::WorthQueryApplicationConditionalProducerAccess<'_, Schema>,
        installation: &mut worth_query_host::facade::primary_graph::WorthQueryConditionalApplicationRuntimeInstallation<
            Schema,
        >,
    ) -> Result<(), worth_query_host::facade::primary_graph::WorthQueryConditionalRuntimeInstallationDenial> {
        let contract = operation_contract(installation.installed_schema().installed_declaration())?;
        let binding = Self::conditional_binding(contract.definition());

        let operation = installation
            .installed_schema()
            .installed_operation(PublishAlternatePlanarOutput::reference::<Schema>())
            .unwrap();
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &binding)
            .unwrap()
            .bind_node(AlternatePlanarReadyNode::reference())
            .unwrap();
        installation.bind_output_readiness::<AlternatePlanarOutputProducer<Schema>, _, _, _, _, _, _>(node, 0)
    }
}
