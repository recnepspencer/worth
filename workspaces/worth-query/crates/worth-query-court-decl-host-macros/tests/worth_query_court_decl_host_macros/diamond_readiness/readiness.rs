//! A readiness joining the two fields every cut writes together.
use std::marker::PhantomData;

use worth_query_decl::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::RecordSelection, *},
    authoring::*,
    binding::QueryBindingDescriptor,
    canonicalization::{canonicalize_request, CanonicalQueryBundle},
    conditional::{
        WorthQueryConditionalNodeLocation as Location, WorthQueryConditionalNodeMarker,
        WorthQueryConditionalNodeRef,
    },
};
use worth_query_host::facade::{
    application_contribution::*,
    domain,
    primary_graph::{
        WorthQueryConditionalApplicationRuntimeInstallation,
        WorthQueryConditionalRuntimeInstallationDenial,
    },
};

use super::schema::*;

/// `Producer` is ready over its sheet's area and perimeter.
pub struct BothOutputs<Producer>(PhantomData<fn() -> Producer>);

type Operation<P> = <<P as WorthQueryApplicationProducerBinding<PanelSchema>>::Operation as ApplicationMutationBinding<PanelSchema>>::Operation;
type Input<P> = <<P as WorthQueryApplicationProducerBinding<PanelSchema>>::Operation as ApplicationMutationBinding<PanelSchema>>::Input;
type Contract<P> =
    WorthQueryOutputReadinessContract<BothOutputs<P>, BothOutputs<P>, BothOutputs<P>>;
type Binding<P> = domain::WorthQueryApplicationConditionalOperationBinding<
    PanelSchema,
    Operation<P>,
    Input<P>,
    BothOutputs<P>,
    BothOutputs<P>,
    BothOutputs<P>,
>;

impl<Producer> WorthQueryConditionalNodeMarker<PanelSchema> for BothOutputs<Producer>
where
    Producer: WorthQueryApplicationProducerBinding<PanelSchema>,
{
    fn node_location() -> Location {
        Location::operation(Producer::IDENTITY).unwrap()
    }
}

impl<Producer> WorthQueryApplicationConditionalBinding<PanelSchema> for BothOutputs<Producer>
where
    Producer: WorthQueryApplicationProducerBinding<PanelSchema>,
{
    type Configuration = ();
    type Installed = ();
    type Operation = Operation<Producer>;
    const IDENTITY: &'static str = Producer::IDENTITY;
    const REQUIRED_PRODUCERS: &'static [&'static str] = &[Producer::IDENTITY];

    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationConditionalPackageContract,
        WorthQueryOutputReadinessContractDenial,
    > {
        let contract = contract::<Producer>(declaration)?;
        let binding = binding::<Producer>(&contract);
        Ok(contract.into_package_contract(binding.portable().clone()))
    }

    fn install(
        (): (),
        _: &WorthQueryApplicationConditionalProducerAccess<'_, PanelSchema>,
        installation: &mut WorthQueryConditionalApplicationRuntimeInstallation<PanelSchema>,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial> {
        let schema = installation.installed_schema();
        let contract = contract::<Producer>(schema.installed_declaration()).unwrap();
        let operation = schema
            .installed_operation(operation_reference::<Producer>())
            .unwrap();
        let node: WorthQueryConditionalNodeRef<_, _, _, BothOutputs<Producer>> =
            WorthQueryConditionalNodeRef::from_declared_location(
                <Self as WorthQueryConditionalNodeMarker<PanelSchema>>::node_location(),
            );
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &binding::<Producer>(&contract))
            .unwrap()
            .bind_node(node)
            .unwrap();
        let ordinal = contract
            .delivery_ordinal(schema, node.declaration(), SheetRow::COL.area)
            .unwrap();
        installation.bind_output_readiness::<Producer, _, _, _, _, _, _>(node, ordinal)
    }
}

fn operation_reference<P>() -> ApplicationOperationRef<PanelSchema, Operation<P>, Input<P>>
where
    P: WorthQueryApplicationProducerBinding<PanelSchema>,
{
    ApplicationOperationRef::from_declaration()
}

fn binding<P>(contract: &Contract<P>) -> Binding<P>
where
    P: WorthQueryApplicationProducerBinding<PanelSchema>,
{
    Binding::<P>::declare(
        operation_reference::<P>(),
        contract.definition().reference(),
    )
}

fn contract<P>(
    declaration: &ErasedApplicationSchemaDeclaration,
) -> Result<Contract<P>, WorthQueryOutputReadinessContractDenial>
where
    P: WorthQueryApplicationProducerBinding<PanelSchema>,
{
    let usage = WorthQueryReadinessFieldUse::DeliveryAndEligibility;
    WorthQueryOutputReadinessContractBuilder::for_field(
        declaration,
        SheetRow::COL.area,
        domain::WorthQueryDomainOperationIdentity::new(P::IDENTITY, 1),
        P::IDENTITY,
        canonical_query(),
        domain::WorthQueryOperationProjectionRole::new("root").unwrap(),
        domain::WorthQueryExecutionStrategyName::new(P::IDENTITY).unwrap(),
        P::IDENTITY,
    )?
    .field_dependency(declaration, SheetRow::COL.area, usage)?
    .field_dependency(declaration, SheetRow::COL.perimeter, usage)?
    .build_typed()
}

fn canonical_query() -> CanonicalQueryBundle {
    let area = SheetRow::COL.area;
    let query = DetailQueryBuilder::new(RootEntityKey::new(area.entity()).unwrap())
        .project(AspectFieldSelector::new(area.aspect(), area.field()).unwrap())
        .build()
        .unwrap()
        .into_raw();
    let shape = DetailResultShapeBuilder::new()
        .field(AuthoredResultShapeField::new(area.aspect(), area.field(), area.field()).unwrap())
        .build()
        .unwrap()
        .into_raw();
    canonicalize_request(
        AuthoredQueryBundleRequest::for_ordinary_read(query, shape, QueryBindingDescriptor::new())
            .unwrap(),
    )
    .unwrap()
}
