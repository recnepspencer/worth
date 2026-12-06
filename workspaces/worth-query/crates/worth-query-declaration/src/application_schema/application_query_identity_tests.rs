use crate::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinition,
    ApplicationQueryDefinitionBuilder, ApplicationQueryDefinitionDenial,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
    ApplicationQueryOrderingDirection, ApplicationQueryParameterRef, ApplicationQueryReference,
    ApplicationQueryResultFieldRef, ApplicationQueryResultRelationRef,
    ApplicationQueryResultShapeBuilder, ApplicationQueryResultTraversalEndpoints,
    ErasedApplicationQueryDefinition, ForwardResultTraversal, ManyResults, ReverseResultTraversal,
};
use crate::facade::application_schema::fragment::select_field;

use super::canonical_identity::{canonical_identity, ApplicationSchemaCanonicalHeader};
use super::{
    ApplicationAbilityRef, ApplicationEntityRef, ApplicationRelationRef, ApplicationSchemaIdentity,
    ApplicationSchemaMember,
};

struct Schema;
struct Entity;
struct Aspect;
struct Parameters;
struct QueryResult;
struct FirstSlot;
struct SecondSlot;
struct Relation;
struct RelationSlot;
struct PredicateParameter;
struct ViewEntity;

crate::worth_query_structured_value_binding!(QueryParametersBinding for Parameters { identity: "Parameters" });
crate::worth_query_structured_value_binding!(QueryResultBinding for QueryResult { identity: "worth.query.test.identity-query-result.v1" });
crate::worth_query_structured_value_binding!(
    NestedResultBinding for () {
        identity: "worth.rust.unit"
    }
);
crate::worth_query_application_query!(
    Query for Schema,
    identity "Query",
    parameters QueryParametersBinding,
    result QueryResultBinding,
    scope Entity => "Entity",
    name "query"
);
worth_query_portable_type!(QueryResult => "worth.query.test.identity-query-result.v1");
worth_query_portable_type!(FirstSlot => "worth.query.test.identity-first-slot.v1");
worth_query_portable_type!(SecondSlot => "worth.query.test.identity-second-slot.v1");
worth_query_portable_type!(RelationSlot => "worth.query.test.identity-relation-slot.v1");

#[test]
fn result_slot_type_changes_definition_without_schema_revision() {
    let first = definition::<FirstSlot>().unwrap().into_erased();
    let second = definition::<SecondSlot>().unwrap().into_erased();

    assert_ne!(first.canonical_basis(), second.canonical_basis());
    assert_eq!(schema_identity(first), schema_identity(second));
}

#[test]
fn duplicate_result_slot_denies_definition_authority() {
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        Query,
        Entity,
        QueryResult,
        QueryResultBinding,
    >::new(entity)
    .field(selector::<FirstSlot>("first"))
    .field(selector::<FirstSlot>("second"))
    .build();
    let denial = ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .build()
        .expect_err("one slot cannot identify two result positions");

    assert_eq!(
        denial,
        ApplicationQueryDefinitionDenial::DuplicateResultSlot
    );
}

#[test]
fn scoped_authorization_requirement_changes_definition_without_schema_revision() {
    let public = definition::<FirstSlot>().unwrap().into_erased();
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let shape = ApplicationQueryResultShapeBuilder::new(entity)
        .field(selector::<FirstSlot>("value"))
        .build();
    let governed = ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(
            ApplicationAbilityRef::<Schema, ViewEntity, Entity>::from_schema_identifiers(
                "ViewEntity",
                "Entity",
            ),
        )
        .build()
        .unwrap()
        .into_erased();

    assert_ne!(public.canonical_basis(), governed.canonical_basis());
    assert_eq!(schema_identity(public), schema_identity(governed));
}

#[test]
fn result_traversal_direction_changes_definition_identity() {
    let forward = relation_definition(ApplicationQueryResultRelationRef::<
        Query,
        RelationSlot,
        Schema,
        Relation,
        Entity,
        Entity,
        ForwardResultTraversal,
        ManyResults,
    >::forward_many("related", relation_reference()));
    let reverse = relation_definition(ApplicationQueryResultRelationRef::<
        Query,
        RelationSlot,
        Schema,
        Relation,
        Entity,
        Entity,
        ReverseResultTraversal,
        ManyResults,
    >::reverse_many("related", relation_reference()));

    assert_ne!(forward.canonical_basis(), reverse.canonical_basis());
}

mod relation_predicate_identity;

#[test]
fn ordering_selector_must_name_a_projected_result_slot() {
    let denial = ordering_definition(selector::<SecondSlot>("value"))
        .expect_err("an absent result slot cannot become ordering authority");

    assert_eq!(
        denial,
        ApplicationQueryDefinitionDenial::UnknownOrderingResultSlot
    );
}

#[test]
fn ordering_selector_contract_must_match_its_projected_slot() {
    let denial = ordering_definition(selector::<FirstSlot>("invented"))
        .expect_err("a forged selector contract cannot become ordering authority");

    assert_eq!(
        denial,
        ApplicationQueryDefinitionDenial::OrderingResultFieldMismatch
    );
}

fn definition<Slot: crate::portable_identity::WorthQueryPortableType>() -> Result<
    ApplicationQueryDefinition<Schema, Query, Parameters, QueryResult, Entity>,
    ApplicationQueryDefinitionDenial,
> {
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let shape = ApplicationQueryResultShapeBuilder::new(entity)
        .field(selector::<Slot>("value"))
        .build();
    ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .build()
}

fn query_reference() -> ApplicationQueryReference<Schema, Query, Parameters, QueryResult, Entity> {
    Query::reference()
}

fn selector<Slot: crate::portable_identity::WorthQueryPortableType>(
    output: &'static str,
) -> ApplicationQueryResultFieldRef<Query, Slot, Schema, Field> {
    ApplicationQueryResultFieldRef::new(
        output,
        select_field::<_, _, _, u64, _, _>(QueryModel, Entity, Aspect, "Field"),
    )
}

fn relation_definition<Direction>(
    relation: ApplicationQueryResultRelationRef<
        Query,
        RelationSlot,
        Schema,
        Relation,
        Entity,
        Entity,
        Direction,
        ManyResults,
    >,
) -> ErasedApplicationQueryDefinition
where
    Direction: ApplicationQueryResultTraversalEndpoints<Entity, Entity, Entity, Entity>,
{
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let nested =
        ApplicationQueryResultShapeBuilder::<Schema, Query, Entity, (), NestedResultBinding>::new(
            entity,
        );
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        Query,
        Entity,
        QueryResult,
        QueryResultBinding,
    >::new(entity)
    .relation(relation, nested)
    .build();
    ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .build()
        .expect("direction-only identity fixture should be valid")
        .into_erased()
}

fn ordering_definition<Slot: crate::portable_identity::WorthQueryPortableType>(
    ordering: ApplicationQueryResultFieldRef<Query, Slot, Schema, Field>,
) -> Result<
    ApplicationQueryDefinition<Schema, Query, Parameters, QueryResult, Entity>,
    ApplicationQueryDefinitionDenial,
> {
    let entity = ApplicationEntityRef::<Schema, Entity>::from_schema_identifier("Entity");
    let shape = ApplicationQueryResultShapeBuilder::new(entity)
        .field(selector::<FirstSlot>("value"))
        .build();
    ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(entity)
        .scope(entity)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .order_by(ordering, ApplicationQueryOrderingDirection::Ascending)
        .build()
}

fn relation_reference() -> ApplicationRelationRef<Schema, Relation, Entity, Entity> {
    ApplicationRelationRef::from_schema_identifiers(
        "Relation", "Entity", "Entity",
        crate::facade::application_schema::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
    )
}

fn schema_identity(definition: ErasedApplicationQueryDefinition) -> ApplicationSchemaIdentity {
    canonical_identity(
        ApplicationSchemaCanonicalHeader {
            owner: "owner",
            name: "Schema",
            major: 1,
            minor: 0,
        },
        &[ApplicationSchemaMember::ApplicationQuery { definition }],
        &[],
    )
}

use super::fragment;
struct QueryModel;
impl fragment::Fragment for QueryModel {
    type Truth = fragment::Branched;
    const NAME: &'static str = "query_model";
    type Bindings = QueryBindings;
    type Members = (Entity,);
}
struct QueryBindings;
impl fragment::BindingSet for QueryBindings {
    type Work<'a> = super::ValueDecodeAdmission<'a>;
    fn with_admission<T>(
        work: &mut Self::Work<'_>,
        run: impl FnOnce(&mut super::ValueDecodeAdmission<'_>) -> T,
    ) -> T {
        run(work)
    }
}
impl fragment::Scalar<u64> for QueryBindings {
    type Binding = super::U64ApplicationValueBinding;
    const WRITABLE: bool = false;
}
impl fragment::Entity for Entity {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Entity";
    type Aspects = (Aspect,);
    type Relations = ();
}
impl fragment::Aspect for Aspect {
    const NAME: &'static str = "Aspect";
    type Row = QueryRow0;
}
struct QueryRow0(u64);
impl fragment::Record<QueryRow0> for QueryBindings {
    fn record() -> impl fragment::Shape<QueryRow0, Self> {
        fragment::field("Field", |row: &QueryRow0| row.0)
            .equality_queryable(true)
            .build(|value, _: &mut super::ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(QueryRow0(value))
            })
    }
}
type Field = fragment::FieldSelection<QueryModel, Entity, Aspect, u64>;
