//! Standard output readiness of one producer over its feature's declared field.
use std::marker::PhantomData;

use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_program::ApplicationFeature,
    application_schema::{
        fragment::RecordSelection, ApplicationOperationRef, ApplicationSchema,
        ErasedApplicationSchemaDeclaration,
    },
    authoring::{
        AspectFieldSelector, AuthoredQueryBundleRequest, AuthoredResultShapeField,
        DetailQueryBuilder, DetailResultShapeBuilder, RootEntityKey,
    },
    binding::QueryBindingDescriptor,
    canonicalization::{canonicalize_request, CanonicalQueryBundle},
    conditional::{
        WorthQueryConditionalNodeLocation, WorthQueryConditionalNodeMarker,
        WorthQueryConditionalNodeRef,
    },
};
use worth_query_execution_query::facade::domain_computation::primary_graph::application_contribution::producer::WorthQueryApplicationProducerBinding;
use worth_query_installation::facade as domain;

use super::output_readiness_contract::{
    WorthQueryOutputReadinessContract, WorthQueryOutputReadinessContractBuilder,
    WorthQueryReadinessFieldUse,
};
use super::{
    WorthQueryApplicationConditionalBinding, WorthQueryApplicationConditionalPackageContract,
    WorthQueryApplicationConditionalProducerAccess,
    WorthQueryConditionalApplicationRuntimeInstallation,
    WorthQueryConditionalRuntimeInstallationDenial,
};
use worth_query_execution_contracts::facade::WorthQueryOutputReadinessContractDenial;

/// The one field whose committed change makes a feature's producers eligible
/// and delivers their inputs. `#[derive(WorthQueryFeature)]` implements it
/// from `readiness = ...`.
pub trait WorthQueryFeatureReadiness<Schema: ApplicationSchema>:
    ApplicationFeature<Schema>
{
    fn delivery() -> impl RecordSelection;
}

/// The readiness conditional of `Producer` over `Feature`'s delivery field.
///
/// It carries the producer's own identity and binds the producer's own
/// operation; its contract and ordinary query read only the declared field.
pub struct WorthQueryProducerReadiness<Feature, Producer>(PhantomData<fn() -> (Feature, Producer)>);

type Operation<S, P> = <<P as WorthQueryApplicationProducerBinding<S>>::Operation as ApplicationMutationBinding<S>>::Operation;
type Input<S, P> = <<P as WorthQueryApplicationProducerBinding<S>>::Operation as ApplicationMutationBinding<S>>::Input;
type Contract<R> = WorthQueryOutputReadinessContract<R, R, R>;
type OperationBinding<S, P, R> = domain::WorthQueryApplicationConditionalOperationBinding<
    S,
    Operation<S, P>,
    Input<S, P>,
    R,
    R,
    R,
>;

impl<Schema, Feature, Producer> WorthQueryConditionalNodeMarker<Schema>
    for WorthQueryProducerReadiness<Feature, Producer>
where
    Schema: ApplicationSchema,
    Feature: 'static,
    Producer: WorthQueryApplicationProducerBinding<Schema>,
{
    fn node_location() -> WorthQueryConditionalNodeLocation {
        WorthQueryConditionalNodeLocation::operation(Producer::IDENTITY)
            .expect("an installed producer identity names its readiness node")
    }
}

impl<Schema, Feature, Producer> WorthQueryApplicationConditionalBinding<Schema>
    for WorthQueryProducerReadiness<Feature, Producer>
where
    Schema: ApplicationSchema + 'static,
    Feature: WorthQueryFeatureReadiness<Schema> + 'static,
    Producer: WorthQueryApplicationProducerBinding<Schema>,
{
    type Configuration = ();
    type Installed = ();
    type Operation = Operation<Schema, Producer>;
    const IDENTITY: &'static str = Producer::IDENTITY;
    const REQUIRED_PRODUCERS: &'static [&'static str] = &[Producer::IDENTITY];

    fn package_contract(
        declaration: &ErasedApplicationSchemaDeclaration,
    ) -> Result<
        WorthQueryApplicationConditionalPackageContract,
        WorthQueryOutputReadinessContractDenial,
    > {
        let contract: Contract<Self> =
            contract(declaration, Feature::delivery(), Producer::IDENTITY)?;
        let binding = operation_binding::<Schema, Producer, Self>(&contract);
        Ok(contract.into_package_contract(binding.portable().clone()))
    }

    fn install(
        _: (),
        _: &WorthQueryApplicationConditionalProducerAccess<'_, Schema>,
        installation: &mut WorthQueryConditionalApplicationRuntimeInstallation<Schema>,
    ) -> Result<(), WorthQueryConditionalRuntimeInstallationDenial> {
        let schema = installation.installed_schema();
        let contract: Contract<Self> = contract(
            schema.installed_declaration(),
            Feature::delivery(),
            Producer::IDENTITY,
        )?;
        let binding = operation_binding::<Schema, Producer, Self>(&contract);
        let operation = schema
            .installed_operation(operation_reference::<Schema, Producer>())
            .map_err(refused("the producer's operation is not installed"))?;
        let node = installation
            .installed_packages()
            .bind_conditional_application_operation(operation, &binding)
            .map_err(refused(
                "the producer's operation does not bind its readiness conditional",
            ))?
            .bind_node(node_reference::<Self>(Producer::IDENTITY)?)
            .map_err(refused(
                "the readiness node is not declared by its operation",
            ))?;
        let ordinal = contract.delivery_ordinal(schema, node.declaration(), Feature::delivery())?;
        installation.bind_output_readiness::<Producer, _, _, _, _, _, _>(node, ordinal)
    }
}

fn contract<R>(
    declaration: &ErasedApplicationSchemaDeclaration,
    delivery: impl RecordSelection,
    identity: &'static str,
) -> Result<Contract<R>, WorthQueryOutputReadinessContractDenial> {
    WorthQueryOutputReadinessContractBuilder::for_field(
        declaration,
        delivery,
        domain::WorthQueryDomainOperationIdentity::new(identity, 1),
        identity,
        canonical_query(delivery)?,
        domain::WorthQueryOperationProjectionRole::new("root")
            .map_err(refused("the readiness projection role is invalid"))?,
        domain::WorthQueryExecutionStrategyName::new(identity).map_err(refused(
            "the producer identity is not a readiness strategy name",
        ))?,
        identity,
    )?
    .field_dependency(
        declaration,
        delivery,
        WorthQueryReadinessFieldUse::DeliveryAndEligibility,
    )?
    .build_typed()
}

/// The ordinary read of the delivery field on its own root entity.
fn canonical_query(
    delivery: impl RecordSelection,
) -> Result<CanonicalQueryBundle, WorthQueryOutputReadinessContractDenial> {
    let (aspect, field) = (delivery.aspect(), delivery.field());
    let query = DetailQueryBuilder::new(
        RootEntityKey::new(delivery.entity())
            .map_err(refused("the readiness field's entity is not a query root"))?,
    )
    .project(
        AspectFieldSelector::new(aspect, field)
            .map_err(refused("the readiness field is not a query projection"))?,
    )
    .build()
    .map_err(refused("the readiness query is invalid"))?
    .into_raw();
    let shape = DetailResultShapeBuilder::new()
        .field(
            AuthoredResultShapeField::new(aspect, field, field)
                .map_err(refused("the readiness field is not a result field"))?,
        )
        .build()
        .map_err(refused("the readiness result shape is invalid"))?
        .into_raw();
    canonicalize_request(
        AuthoredQueryBundleRequest::for_ordinary_read(query, shape, QueryBindingDescriptor::new())
            .map_err(refused("the readiness query is not an ordinary read"))?,
    )
    .map_err(refused("the readiness query is not canonical"))
}

fn operation_reference<S, P>() -> ApplicationOperationRef<S, Operation<S, P>, Input<S, P>>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    ApplicationOperationRef::from_declaration()
}

fn operation_binding<S, P, R>(contract: &Contract<R>) -> OperationBinding<S, P, R>
where
    S: ApplicationSchema,
    P: WorthQueryApplicationProducerBinding<S>,
{
    domain::WorthQueryApplicationConditionalOperationBinding::declare(
        operation_reference::<S, P>(),
        contract.definition().reference(),
    )
}

fn node_reference<R>(
    identity: &'static str,
) -> Result<WorthQueryConditionalNodeRef<R, R, R, R>, WorthQueryOutputReadinessContractDenial> {
    WorthQueryConditionalNodeLocation::operation(identity)
        .map(WorthQueryConditionalNodeRef::from_declared_location)
        .map_err(refused("the producer identity is not a readiness node"))
}

fn refused<Cause>(
    detail: &'static str,
) -> impl FnOnce(Cause) -> WorthQueryOutputReadinessContractDenial {
    move |_| WorthQueryOutputReadinessContractDenial::from_detail(detail)
}
