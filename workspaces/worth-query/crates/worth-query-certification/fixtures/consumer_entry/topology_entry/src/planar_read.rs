use super::fixture_values::PositiveLength;
use super::runtime_api::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionRow,
};
use super::*;
use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::{
    application_query::*, application_schema::*, worth_query_portable_type,
    worth_query_structured_value_binding,
};

#[derive(Clone, Debug)]
pub struct PlanarRead {
    pub body_key: String,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanarReadResult {
    pub body_key: String,
    pub y: PositiveLength,
}
pub struct PlanarReadParameters;
worth_query_structured_value_binding!(pub PlanarReadInputBinding for PlanarRead {identity:"worth.query.certification.planar-read-input.v1"});
worth_query_structured_value_binding!(pub PlanarReadParametersBinding for PlanarReadParameters {identity:"worth.query.certification.planar-read-parameters.v1"});
worth_query_structured_value_binding!(pub PlanarReadResultBinding for PlanarReadResult {identity:"worth.query.certification.planar-read-result.v1"});
pub struct PlanarQuery;
pub struct PositionYSlot;
pub struct BodyKeySlot;
pub struct PlanarSuccessorSlot;
pub struct SuccessorPositionYSlot;
pub struct SecondSuccessorSlot;
pub struct SecondSuccessorPositionYSlot;
worth_query_portable_type!(PositionYSlot => "worth.query.certification.planar-position-y-slot.v1");
worth_query_portable_type!(BodyKeySlot => "worth.query.certification.planar-body-key-slot.v1");
worth_query_portable_type!(PlanarSuccessorSlot => "worth.query.certification.planar-successor-slot.v1");
worth_query_portable_type!(SuccessorPositionYSlot => "worth.query.certification.successor-position-y-slot.v1");
worth_query_portable_type!(SecondSuccessorSlot => "worth.query.certification.second-successor-slot.v1");
worth_query_portable_type!(SecondSuccessorPositionYSlot => "worth.query.certification.second-successor-position-y-slot.v1");
impl<Schema: TopologyModelBinding> ApplicationQueryMarkerIdentity<Schema> for PlanarQuery {
    type ParameterBinding = PlanarReadParametersBinding;
    type ResultBinding = PlanarReadResultBinding;
    type Scope = Body;
    const IDENTIFIER: &'static str = "PlanarQuery";
    const QUERY_TYPE_NAME: &'static str = "worth.query.certification.planar-query.v1";
    const SCOPE_TYPE_NAME: &'static str = "Body";
}
pub fn planar_query_definition<Schema: TopologyModelBinding>() -> ApplicationQueryDefinitionBuilder<
    Schema,
    PlanarQuery,
    PlanarReadParameters,
    PlanarReadResult,
    Body,
> {
    let second_successor_shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PlanarQuery,
        Body,
        PlanarReadResult,
        PlanarReadResultBinding,
    >::new(Body::reference())
    .field(second_successor_position_y_result());
    let successor_shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PlanarQuery,
        Body,
        PlanarReadResult,
        PlanarReadResultBinding,
    >::new(Body::reference())
    .field(successor_position_y_result())
    .relation(second_successor_result(), second_successor_shape);
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PlanarQuery,
        Body,
        PlanarReadResult,
        PlanarReadResultBinding,
    >::new(Body::reference())
    .field(body_key_result())
    .field(position_y_result())
    .relation(planar_successor_result(), successor_shape)
    .build();
    ApplicationQueryDefinitionBuilder::declare(ApplicationQueryReference::<
        Schema,
        PlanarQuery,
        PlanarReadParameters,
        PlanarReadResult,
        Body,
    >::from_declaration())
    .root(Body::reference())
    .scope(Body::reference())
    .result_shape(shape)
    .cardinality(ApplicationQueryCardinality::ExactlyOne)
    .disclosure(ApplicationQueryDisclosureContract::public())
    .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
    .lanes(ApplicationQueryLaneEligibility::one_shot())
    .public()
}
fn successor_position_y_result<Schema: TopologyModelBinding>(
) -> ApplicationQueryResultFieldRef<PlanarQuery, SuccessorPositionYSlot, Schema, PositionY> {
    ApplicationQueryResultFieldRef::new(
        "successor_y",
        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
            TopologyRecords,
            Body,
            PlanarPosition,
            "PositionY",
        ),
    )
}
fn planar_successor_result<Schema: TopologyModelBinding>() -> ApplicationQueryResultRelationRef<
    PlanarQuery,
    PlanarSuccessorSlot,
    Schema,
    PlanarSuccessor,
    Body,
    Body,
    ForwardResultTraversal,
    ExactlyOneResult,
> {
    ApplicationQueryResultRelationRef::forward_one("successor", PlanarSuccessor::reference())
}
fn second_successor_result<Schema: TopologyModelBinding>() -> ApplicationQueryResultRelationRef<
    PlanarQuery,
    SecondSuccessorSlot,
    Schema,
    PlanarSuccessor,
    Body,
    Body,
    ForwardResultTraversal,
    ExactlyOneResult,
> {
    ApplicationQueryResultRelationRef::forward_one("second_successor", PlanarSuccessor::reference())
}
fn second_successor_position_y_result<Schema: TopologyModelBinding>(
) -> ApplicationQueryResultFieldRef<PlanarQuery, SecondSuccessorPositionYSlot, Schema, PositionY> {
    ApplicationQueryResultFieldRef::new(
        "second_successor_y",
        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
            TopologyRecords,
            Body,
            PlanarPosition,
            "PositionY",
        ),
    )
}
fn position_y_result<Schema: TopologyModelBinding>(
) -> ApplicationQueryResultFieldRef<PlanarQuery, PositionYSlot, Schema, PositionY> {
    ApplicationQueryResultFieldRef::new(
        "y",
        select_field::<_, _, _, <PositionY as RecordSelection>::Value, _, _>(
            TopologyRecords,
            Body,
            PlanarPosition,
            "PositionY",
        ),
    )
}
impl<Schema: TopologyModelBinding> WorthQueryApplicationProjection<Schema, PlanarQuery>
    for PlanarReadResult
{
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, PlanarQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            body_key: row.field(body_key_result())?,
            y: row.field(position_y_result())?,
        })
    }
}
fn body_key_result<Schema: TopologyModelBinding>(
) -> ApplicationQueryResultFieldRef<PlanarQuery, BodyKeySlot, Schema, BodyKey> {
    ApplicationQueryResultFieldRef::new(
        "body_key",
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
    )
}
pub struct PlanarReadBinding<Schema>(PhantomData<fn() -> Schema>);
pub type PlanarReadScope = ApplicationQueryFieldScope<BodyKey>;
impl<Schema: TopologyModelBinding> ApplicationQueryBinding<Schema> for PlanarReadBinding<Schema> {
    type Input = PlanarRead;
    type InputBinding = PlanarReadInputBinding;
    type Query = PlanarQuery;
    type ParameterBinding = PlanarReadParametersBinding;
    type ResultBinding = PlanarReadResultBinding;
    type ScopeBinding = PlanarReadScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;
    const IDENTITY: &'static str = "worth.query.certification.planar-read.v1";
    const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(1);
    fn scope_field() -> BodyKey {
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey")
    }
    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        ConsumerPrincipalBinding,
        ExternalPrincipalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        ConsumerPrincipalBinding::reference()
    }
}
impl<Schema: TopologyModelBinding> ApplicationQueryIntent<Schema> for PlanarRead {
    type Binding = PlanarReadBinding<Schema>;
    fn parameters(&self) -> ApplicationQueryParameterSet<PlanarQuery> {
        ApplicationQueryParameterSet::new()
    }
    fn into_scope(self) -> PlanarReadScope {
        PlanarReadScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.body_key,
        )
    }
}
