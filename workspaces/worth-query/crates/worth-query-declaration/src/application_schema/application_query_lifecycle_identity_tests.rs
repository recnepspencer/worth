use super::{
    ApplicationEffectMarkerIdentity, ApplicationEffectRef, ApplicationEntityRef,
    ApplicationRelationRef,
};
use crate::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
    ApplicationQueryLiveCauseBinding, ApplicationQueryOrderingDirection, ApplicationQueryReference,
    ApplicationQueryResultFieldRef, ApplicationQueryResultRelationRef,
    ApplicationQueryResultShapeBuilder, ErasedApplicationQueryDefinition, ForwardResultTraversal,
    ManyResults,
};
use crate::facade::application_schema::fragment::select_field;
pub(super) struct Schema;
struct Root;
struct Child;
struct RootAspect;
struct ChildAspect;
struct Relation;
struct Parameters;
struct OtherParameters;
struct QueryResult;
struct OtherQueryResult;
struct OtherScope;
struct RootIdentitySlot;
struct ChildIdentitySlot;
struct ChildRelationSlot;
struct Effect;
mod identity_axes;

worth_query_portable_type!(Cause => "worth.query.test.query-live-cause.v1");
crate::worth_query_structured_value_binding!(
    pub(super) CauseBinding for Cause {
        identity: "worth.query.test.query-live-cause.v1"
    }
);
crate::worth_query_structured_value_binding!(
    ChildResultBinding for () {
        identity: "worth.rust.unit"
    }
);
worth_query_portable_type!(QueryResult => "worth.query.test.lifecycle.query-result.v1");
worth_query_portable_type!(OtherQueryResult => "worth.query.test.lifecycle.other-result.v1");
worth_query_portable_type!(RootIdentitySlot => "worth.query.test.lifecycle.root-slot.v1");
worth_query_portable_type!(ChildIdentitySlot => "worth.query.test.lifecycle.child-slot.v1");
worth_query_portable_type!(ChildRelationSlot => "worth.query.test.lifecycle.relation-slot.v1");
worth_query_portable_type!(LiveBinding => "worth.query.test.lifecycle.live-binding.v1");
worth_query_portable_type!(OtherLiveBinding => "worth.query.test.lifecycle.other-binding.v1");
crate::worth_query_structured_value_binding!(QueryParametersBinding for Parameters { identity: "Parameters" });
crate::worth_query_structured_value_binding!(QueryResultBinding for QueryResult { identity: "worth.query.test.lifecycle.query-result.v1" });
crate::worth_query_application_query!(
    Query for Schema,
    identity "Query",
    parameters QueryParametersBinding,
    result QueryResultBinding,
    scope Root => "Root",
    name "query"
);
crate::worth_query_structured_value_binding!(OtherQueryParametersBinding for Parameters { identity: "Parameters" });
crate::worth_query_structured_value_binding!(OtherQueryResultBinding for QueryResult { identity: "worth.query.test.lifecycle.query-result.v1" });
crate::worth_query_application_query!(
    OtherQuery for Schema,
    identity "worth.query.test.lifecycle.other-query.v1",
    parameters OtherQueryParametersBinding,
    result OtherQueryResultBinding,
    scope Root => "Root",
    name "query"
);
crate::worth_query_structured_value_binding!(OtherParametersQueryParametersBinding for OtherParameters { identity: "OtherParameters" });
crate::worth_query_structured_value_binding!(OtherParametersQueryResultBinding for QueryResult { identity: "worth.query.test.lifecycle.query-result.v1" });
crate::worth_query_application_query!(
    OtherParametersQuery for Schema,
    identity "Query",
    parameters OtherParametersQueryParametersBinding,
    result OtherParametersQueryResultBinding,
    scope Root => "Root",
    name "query"
);
crate::worth_query_structured_value_binding!(OtherResultQueryParametersBinding for Parameters { identity: "Parameters" });
crate::worth_query_structured_value_binding!(OtherResultQueryResultBinding for OtherQueryResult { identity: "worth.query.test.lifecycle.other-result.v1" });
crate::worth_query_application_query!(
    OtherResultQuery for Schema,
    identity "Query",
    parameters OtherResultQueryParametersBinding,
    result OtherResultQueryResultBinding,
    scope Root => "Root",
    name "query"
);
crate::worth_query_structured_value_binding!(OtherScopeQueryParametersBinding for Parameters { identity: "Parameters" });
crate::worth_query_structured_value_binding!(OtherScopeQueryResultBinding for QueryResult { identity: "worth.query.test.lifecycle.query-result.v1" });
crate::worth_query_application_query!(
    OtherScopeQuery for Schema,
    identity "Query",
    parameters OtherScopeQueryParametersBinding,
    result OtherScopeQueryResultBinding,
    scope OtherScope => "OtherScope",
    name "query"
);

impl ApplicationEffectMarkerIdentity<Schema> for Effect {
    type PayloadBinding = CauseBinding;
    const IDENTIFIER: &'static str = "Cause";
}

#[derive(Clone)]
pub(super) struct Cause {
    root: u64,
    child: u64,
}

struct LiveBinding;
struct OtherLiveBinding;

impl ApplicationQueryLiveCauseBinding<Schema, Query, Root, Child> for LiveBinding {
    type Effect = Effect;
    type PayloadBinding = CauseBinding;
    type ScopeIdentityBinding = crate::application_schema::U64ApplicationValueBinding;
    type TargetIdentityBinding = crate::application_schema::U64ApplicationValueBinding;

    fn effect() -> ApplicationEffectRef<Schema, Self::Effect, Cause> {
        ApplicationEffectRef::from_declaration()
    }

    fn scope_identity(payload: &Cause) -> u64 {
        payload.root
    }

    fn target_identity(payload: &Cause) -> u64 {
        payload.child
    }
}

impl ApplicationQueryLiveCauseBinding<Schema, Query, Root, Child> for OtherLiveBinding {
    type Effect = Effect;
    type PayloadBinding = CauseBinding;
    type ScopeIdentityBinding = crate::application_schema::U64ApplicationValueBinding;
    type TargetIdentityBinding = crate::application_schema::U64ApplicationValueBinding;

    fn effect() -> ApplicationEffectRef<Schema, Self::Effect, Cause> {
        ApplicationEffectRef::from_declaration()
    }

    fn scope_identity(payload: &Cause) -> u64 {
        payload.root
    }

    fn target_identity(payload: &Cause) -> u64 {
        payload.child
    }
}

fn typed_definition<QueryMarker>() -> ErasedApplicationQueryDefinition
where
    QueryMarker: crate::application_query::ApplicationQueryMarkerIdentity<Schema>,
{
    let root = ApplicationEntityRef::<Schema, Root>::from_schema_identifier("Root");
    let scope = ApplicationEntityRef::<Schema, QueryMarker::Scope>::from_schema_identifier("Root");
    let identity =
        ApplicationQueryResultFieldRef::<QueryMarker, RootIdentitySlot, Schema, RootIdentity>::new(
            "root",
            root_identity_field(),
        );
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        QueryMarker,
        Root,
        <QueryMarker::ResultBinding as crate::application_schema::ApplicationStructuredValueBinding>::Value,
        QueryMarker::ResultBinding,
    >::new(root)
    .field(identity)
    .build();
    ApplicationQueryDefinitionBuilder::declare(ApplicationQueryReference::<
        Schema,
        QueryMarker,
        <QueryMarker::ParameterBinding as crate::application_schema::ApplicationStructuredValueBinding>::Value,
        <QueryMarker::ResultBinding as crate::application_schema::ApplicationStructuredValueBinding>::Value,
        QueryMarker::Scope,
    >::from_declaration())
    .root(root)
    .scope(scope)
    .result_shape(shape)
    .cardinality(ApplicationQueryCardinality::ExactlyOne)
    .disclosure(ApplicationQueryDisclosureContract::public())
    .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
    .lanes(ApplicationQueryLaneEligibility::one_shot())
    .public()
    .build()
    .expect("typed identity fixture must be lawful")
    .into_erased()
}

fn collection_definition(continuation: bool) -> ErasedApplicationQueryDefinition {
    let root = root_entity();
    let child = child_entity();
    let child_shape =
        ApplicationQueryResultShapeBuilder::<Schema, Query, Child, (), ChildResultBinding>::new(
            child,
        )
        .field(child_identity());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        Query,
        Root,
        QueryResult,
        QueryResultBinding,
    >::new(root)
    .field(root_identity())
    .relation(children(), child_shape)
    .build();
    let builder = ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(root)
        .scope(root)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .order_by(
            child_identity(),
            ApplicationQueryOrderingDirection::Ascending,
        );
    let builder = if continuation {
        builder.continue_by(children())
    } else {
        builder
    };
    builder
        .build()
        .expect("continuation identity fixture must be lawful")
        .into_erased()
}

fn live_definition<Binding>() -> ErasedApplicationQueryDefinition
where
    Binding: ApplicationQueryLiveCauseBinding<
        Schema,
        Query,
        Root,
        Child,
        ScopeIdentityBinding = crate::application_schema::U64ApplicationValueBinding,
        TargetIdentityBinding = crate::application_schema::U64ApplicationValueBinding,
    >,
{
    let root = root_entity();
    let child = child_entity();
    let child_shape =
        ApplicationQueryResultShapeBuilder::<Schema, Query, Child, (), ChildResultBinding>::new(
            child,
        )
        .field(child_identity());
    let shape = ApplicationQueryResultShapeBuilder::<
        Schema,
        Query,
        Root,
        QueryResult,
        QueryResultBinding,
    >::new(root)
    .field(root_identity())
    .relation(children(), child_shape)
    .build();
    ApplicationQueryDefinitionBuilder::declare(query_reference())
        .root(root)
        .scope(root)
        .result_shape(shape)
        .cardinality(ApplicationQueryCardinality::ExactlyOne)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot().with_live())
        .public()
        .order_by(
            child_identity(),
            ApplicationQueryOrderingDirection::Ascending,
        )
        .continue_by(children())
        .live_by::<Child, Binding>(root_identity(), child_identity())
        .build()
        .expect("live identity fixture must be lawful")
        .into_erased()
}

fn query_reference() -> ApplicationQueryReference<Schema, Query, Parameters, QueryResult, Root> {
    Query::reference()
}

fn root_entity() -> ApplicationEntityRef<Schema, Root> {
    ApplicationEntityRef::from_schema_identifier("Root")
}

fn child_entity() -> ApplicationEntityRef<Schema, Child> {
    ApplicationEntityRef::from_schema_identifier("Child")
}

fn root_identity_field() -> RootIdentity {
    select_field::<_, _, _, u64, _, _>(QueryModel, Root, RootAspect, "Id")
}

fn root_identity() -> ApplicationQueryResultFieldRef<Query, RootIdentitySlot, Schema, RootIdentity>
{
    ApplicationQueryResultFieldRef::new("root", root_identity_field())
}

fn child_identity(
) -> ApplicationQueryResultFieldRef<Query, ChildIdentitySlot, Schema, ChildIdentity> {
    ApplicationQueryResultFieldRef::new(
        "child",
        select_field::<_, _, _, u64, _, _>(QueryModel, Child, ChildAspect, "Id"),
    )
}

fn children() -> ApplicationQueryResultRelationRef<
    Query,
    ChildRelationSlot,
    Schema,
    Relation,
    Root,
    Child,
    ForwardResultTraversal,
    ManyResults,
> {
    ApplicationQueryResultRelationRef::forward_many(
        "children",
        ApplicationRelationRef::from_schema_identifiers(
            "Children", "Root", "Child",
            crate::facade::application_schema::ApplicationRelationIntegrity::same_context_unbounded_retain_dangling(),
        ),
    )
}

use super::fragment;
struct QueryModel;
impl fragment::Fragment for QueryModel {
    type Truth = fragment::Branched;
    const NAME: &'static str = "query_model";
    type Bindings = QueryBindings;
    type Members = (Root, Child);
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
impl fragment::Entity for Root {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Root";
    type Aspects = (RootAspect,);
    type Relations = ();
}
impl fragment::Entity for Child {
    type Placement = fragment::Inherited;
    const NAME: &'static str = "Child";
    type Aspects = (ChildAspect,);
    type Relations = ();
}
impl fragment::Aspect for RootAspect {
    const NAME: &'static str = "Identity";
    type Row = QueryRow0;
}
impl fragment::Aspect for ChildAspect {
    const NAME: &'static str = "Identity";
    type Row = QueryRow0;
}
struct QueryRow0(u64);
impl fragment::Record<QueryRow0> for QueryBindings {
    fn record() -> impl fragment::Shape<QueryRow0, Self> {
        fragment::field("Id", |row: &QueryRow0| row.0)
            .equality_queryable(true)
            .build(|value, _: &mut super::ValueDecodeAdmission<'_>| {
                Ok::<_, std::convert::Infallible>(QueryRow0(value))
            })
    }
}
type RootIdentity = fragment::FieldSelection<QueryModel, Root, RootAspect, u64>;
type ChildIdentity = fragment::FieldSelection<QueryModel, Child, ChildAspect, u64>;
