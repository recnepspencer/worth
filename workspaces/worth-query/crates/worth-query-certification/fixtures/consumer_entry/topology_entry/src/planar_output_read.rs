use std::marker::PhantomData;
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;

use worth_query_consumer_values::PositiveLength;
use worth_query_decl::facade::{
    application_query::*, application_schema::*, worth_query_portable_type,
    worth_query_structured_value_binding,
};
use worth_query_host::facade::primary_graph::{
    WorthQueryApplicationProjection, WorthQueryApplicationProjectionDenial,
    WorthQueryApplicationProjectionRow,
};

use super::*;

#[derive(Clone, Debug, serde::Serialize)]
pub struct PlanarOutputRead {
    pub body_key: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlanarOutputReadResult {
    pub body_key: String,
    pub successor_body_key: String,
    pub value: PositiveLength,
}

pub struct PlanarOutputReadParameters;
worth_query_structured_value_binding!(pub PlanarOutputReadInputBinding for PlanarOutputRead {
    identity: "worth.query.certification.planar-output-read-input.v1"
});
worth_query_structured_value_binding!(pub PlanarOutputReadParametersBinding for PlanarOutputReadParameters {
    identity: "worth.query.certification.planar-output-read-parameters.v1"
});
worth_query_structured_value_binding!(pub PlanarOutputReadResultBinding for PlanarOutputReadResult {
    identity: "worth.query.certification.planar-output-read-result.v1"
});

pub struct PlanarOutputQuery;
pub struct PlanarOutputBodyKeySlot;
pub struct PlanarOutputSuccessorSlot;
pub struct PlanarOutputSuccessorBodyKeySlot;
pub struct PlanarOutputValueSlot;
worth_query_portable_type!(PlanarOutputBodyKeySlot => "worth.query.certification.planar-output-body-key-slot.v1");
worth_query_portable_type!(PlanarOutputSuccessorSlot => "worth.query.certification.planar-output-successor-slot.v1");
worth_query_portable_type!(PlanarOutputSuccessorBodyKeySlot => "worth.query.certification.planar-output-successor-body-key-slot.v1");
worth_query_portable_type!(PlanarOutputValueSlot => "worth.query.certification.planar-output-value-slot.v1");

impl<Schema: TopologySchemaBinding> ApplicationQueryMarkerIdentity<Schema> for PlanarOutputQuery {
    type ParameterBinding = PlanarOutputReadParametersBinding;
    type ResultBinding = PlanarOutputReadResultBinding;
    type Scope = Body;

    const IDENTIFIER: &'static str = "PlanarOutputQuery";
    const QUERY_TYPE_NAME: &'static str = "worth.query.certification.planar-output-query.v1";
    const SCOPE_TYPE_NAME: &'static str = "Body";
}

pub fn planar_output_query_definition<Schema: TopologySchemaBinding>(
) -> ApplicationQueryDefinitionBuilder<
    Schema,
    PlanarOutputQuery,
    PlanarOutputReadParameters,
    PlanarOutputReadResult,
    Body,
> {
    let successor_shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PlanarOutputQuery,
        Body,
        PlanarOutputReadResult,
        PlanarOutputReadResultBinding,
    >::new(Body::reference())
    .field(successor_body_key_result());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        PlanarOutputQuery,
        Body,
        PlanarOutputReadResult,
        PlanarOutputReadResultBinding,
    >::new(Body::reference())
    .field(body_key_result())
    .field(output_value_result())
    .relation(output_successor_result(), successor_shape)
    .build();
    ApplicationQueryDefinitionBuilder::declare(ApplicationQueryReference::<
        Schema,
        PlanarOutputQuery,
        PlanarOutputReadParameters,
        PlanarOutputReadResult,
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

fn body_key_result<Schema: TopologySchemaBinding>(
) -> ApplicationQueryResultFieldRef<PlanarOutputQuery, PlanarOutputBodyKeySlot, Schema, BodyKey> {
    ApplicationQueryResultFieldRef::new(
        "body_key",
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
    )
}

fn output_value_result<Schema: TopologySchemaBinding>(
) -> ApplicationQueryResultFieldRef<PlanarOutputQuery, PlanarOutputValueSlot, Schema, Length> {
    ApplicationQueryResultFieldRef::new(
        "value",
        select_field::<_, _, _, <Length as RecordSelection>::Value, _, _>(
            TopologyRecords,
            Body,
            Geometry,
            "Length",
        ),
    )
}

fn output_successor_result<Schema: TopologySchemaBinding>() -> ApplicationQueryResultRelationRef<
    PlanarOutputQuery,
    PlanarOutputSuccessorSlot,
    Schema,
    PlanarSuccessor,
    Body,
    Body,
    ForwardResultTraversal,
    ExactlyOneResult,
> {
    ApplicationQueryResultRelationRef::forward_one("successor", PlanarSuccessor::reference())
}

fn successor_body_key_result<Schema: TopologySchemaBinding>() -> ApplicationQueryResultFieldRef<
    PlanarOutputQuery,
    PlanarOutputSuccessorBodyKeySlot,
    Schema,
    BodyKey,
> {
    ApplicationQueryResultFieldRef::new(
        "successor_body_key",
        select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
    )
}

impl<Schema: TopologySchemaBinding> WorthQueryApplicationProjection<Schema, PlanarOutputQuery>
    for PlanarOutputReadResult
{
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, PlanarOutputQuery>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self {
            body_key: row.field(body_key_result())?,
            successor_body_key: row
                .one(output_successor_result())?
                .field(successor_body_key_result())?,
            value: row.field(output_value_result())?,
        })
    }
}

pub struct PlanarOutputReadBinding<Schema>(PhantomData<fn() -> Schema>);
pub type PlanarOutputReadScope = ApplicationQueryFieldScope<BodyKey>;

impl<Schema: TopologySchemaBinding> ApplicationQueryBinding<Schema>
    for PlanarOutputReadBinding<Schema>
{
    type Input = PlanarOutputRead;
    type InputBinding = PlanarOutputReadInputBinding;
    type Query = PlanarOutputQuery;
    type ParameterBinding = PlanarOutputReadParametersBinding;
    type ResultBinding = PlanarOutputReadResultBinding;
    type ScopeBinding = PlanarOutputReadScope;
    type PrincipalBinding = ConsumerPrincipalBinding;
    type Mapping = ExternalPrincipalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;

    const IDENTITY: &'static str = "worth.query.certification.planar-output-read.v1";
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

impl<Schema: TopologySchemaBinding> ApplicationQueryIntent<Schema> for PlanarOutputRead {
    type Binding = PlanarOutputReadBinding<Schema>;

    fn parameters(&self) -> ApplicationQueryParameterSet<PlanarOutputQuery> {
        ApplicationQueryParameterSet::new()
    }

    fn into_scope(self) -> PlanarOutputReadScope {
        PlanarOutputReadScope::new(
            select_field::<_, _, _, String, _, _>(TopologyRecords, Body, PlanarPosition, "BodyKey"),
            self.body_key,
        )
    }
}
