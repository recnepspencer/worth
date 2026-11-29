//! Fresh runtime readiness route reuses the exact portable Generate contract.
use super::Producer;
use crate::application_invariant_acceptance::managed_index::maintained as catalog;
use catalog::generated::{
    operation::GenerateItem,
    readiness::{binding, contract, ReadyNode},
};
use catalog::schema::*;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_host::facade::{application_contribution::*, declaration::application_schema::*};
pub struct Readiness;
impl WorthQueryApplicationConditionalBinding<Catalog> for Readiness {
    type Configuration = ();
    type Installed = ();
    type Operation = GenerateItem;
    const IDENTITY: &'static str = "maintained-generated.applied-nested-source.readiness.v1";
    const REQUIRED_PRODUCERS: &'static [&'static str] =
        &[<Producer as WorthQueryApplicationProducerBinding<Catalog>>::IDENTITY];
    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationConditionalPackageContract,
        WorthQueryOutputReadinessContractDenial,
    > {
        let contract = contract(declaration)?;
        let binding = binding(&contract);
        Ok(contract.into_package_contract(binding.portable().clone()))
    }
    fn install(
        _: (),
        _: &WorthQueryApplicationConditionalProducerAccess<'_, Catalog>,
        installation: &mut worth_query_host::facade::primary_graph::WorthQueryConditionalApplicationRuntimeInstallation<Catalog>,
    ) -> Result<
        (),
        worth_query_host::facade::primary_graph::WorthQueryConditionalRuntimeInstallationDenial,
    > {
        let contract = contract(installation.installed_schema().installed_declaration()).unwrap();
        let operation = installation
            .installed_schema()
            .installed_operation(GenerateItem::reference())
            .unwrap();
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &binding(&contract))
            .unwrap()
            .bind_node(ReadyNode::reference())
            .unwrap();
        let ordinal = contract
            .delivery_ordinal(
                installation.installed_schema(),
                node.declaration(),
                select_field::<_, _, _, <ItemName as RecordSelection>::Value, _, _>(crate::application_invariant_acceptance::managed_index::maintained::schema::CatalogRecords, crate::application_invariant_acceptance::managed_index::maintained::schema::Item, crate::application_invariant_acceptance::managed_index::maintained::schema::ItemFacts, "ItemName"),
            )
            .unwrap();
        installation.bind_output_readiness::<Producer, _, _, _, _, _, _>(node, ordinal)
    }
}
