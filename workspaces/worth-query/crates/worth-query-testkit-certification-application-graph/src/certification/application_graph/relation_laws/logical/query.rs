use super::{
    super::history::{InputBinding, Parameters, ReadInput},
    court::*,
};
use std::num::NonZeroUsize;
use worth_query_decl::facade::{
    application_query::*, worth_query_application_query, worth_query_portable_type,
    worth_query_structured_value_binding,
};

type Schema = GraphSchema<Logical>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Row(u64);
worth_query_portable_type!(Row => "worth.query.projected-component.row.v1");
worth_query_structured_value_binding!(pub ResultBinding for Row { identity: "worth.query.projected-component.row.v1" });
worth_query_application_query!(pub Query for Schema, identity "UseComponentCensus", parameters Parameters,
    result ResultBinding, scope GraphNode<Schema> => "Node", name "use_component_census");

pub struct Key;
pub struct Components;
worth_query_portable_type!(Key => "worth.query.projected-component.key.v1");
worth_query_portable_type!(Components => "worth.query.projected-component.census.v1");

fn key() -> ApplicationQueryResultFieldRef<Query, Key, Schema, GraphKey<Schema>> {
    ApplicationQueryResultFieldRef::new("key", node_key::<Schema>())
}

fn components(
) -> ApplicationQueryComponentRef<Schema, Query, Components, UseComponents, GraphNode<Schema>> {
    ApplicationQueryComponentRef::projected_census(
        "components",
        UseComponents::reference(),
        Uses::reference(),
    )
}

pub struct Binding;
impl ApplicationQueryBinding<Schema> for Binding {
    type Input = ReadInput;
    type InputBinding = InputBinding;
    type Query = Query;
    type ParameterBinding = Parameters;
    type ResultBinding = ResultBinding;
    type ScopeBinding = ApplicationQueryFieldScope<GraphKey<Schema>>;
    type PrincipalBinding = GraphPrincipal;
    type Mapping = ExternalMapping;
    type Principal = Principal;
    type PrincipalIdentity = u64;
    type PrincipalIdentityBinding = U64ApplicationValueBinding;

    const IDENTITY: &'static str = "worth.query.projected-component.read.v1";
    const LIMITS: ApplicationQueryBindingLimits = ApplicationQueryBindingLimits::results(4);

    fn scope_field() -> GraphKey<Schema> {
        node_key::<Schema>()
    }

    fn principal_binding() -> ApplicationPrincipalBindingRef<
        Schema,
        GraphPrincipal,
        ExternalMapping,
        Principal,
        u64,
        U64ApplicationValueBinding,
    > {
        GraphPrincipal::reference()
    }
}

impl WorthQueryApplicationProjection<Schema, Query> for Row {
    fn project(
        row: &WorthQueryApplicationProjectionRow<'_, Schema, Query>,
    ) -> Result<Self, WorthQueryApplicationProjectionDenial> {
        Ok(Self(row.field(key())?))
    }
}

pub(super) fn declare(
    schema: ApplicationSchemaDeclarationBuilder<Schema>,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let query = ApplicationQueryDefinitionBuilder::declare(Query::reference())
        .root(node::<Schema>())
        .scope(node::<Schema>())
        .result_shape(
            ApplicationQueryResultShapeBuilder::<
                Schema,
                Query,
                GraphNode<Schema>,
                Row,
                ResultBinding,
            >::new(node())
            .field(key())
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(ApplicationQueryDisclosureContract::public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .root_path(
            ApplicationQueryRootPath::from(node::<Schema>()).forward_closure(precedes::<Schema>()),
        )
        .component_selection(components());
    schema
        .application_query(query)
        .application_query_binding::<Binding>()
}

pub fn assert_projected_census_retains_distinct_cohorts() {
    let world = install::<Logical>(2, &[(0, 1), (1, 0)]);
    let request = request_scope();
    let runtime = world.application.runtime();
    let principal = authenticate_operator(runtime.installed_schema(), &request);
    runtime
        .with_application_advancement(&request, |phase| {
            let binding = runtime
                .installed_schema()
                .installed_query_binding::<Binding>()
                .unwrap();
            let selected = runtime
                .on_branch(world.application.current_world())
                .select(&phase)
                .unwrap();
            let principal = selected
                .resolve_authenticated_principal(
                    &phase,
                    binding.principal_binding(),
                    &principal,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let scope = selected
                .resolve_entity(
                    &phase,
                    node_key::<Schema>(),
                    0,
                    &request,
                    WorthQueryPrincipalResolutionMode::Ordinary,
                )
                .unwrap();
            let access = WorthQueryApplicationQueryAccessContext::new(&principal, &scope);
            let plan = selected
                .admit_application_query(
                    &phase,
                    binding.query(),
                    &access,
                    ApplicationQueryParameterSet::new(),
                    WorthQueryProductQueryControls::new(NonZeroUsize::new(4).unwrap(), &request),
                )
                .unwrap();
            let result = runtime
                .execute_application_query_one_shot(&phase, plan)
                .unwrap();
            let groups = result.components(components()).unwrap();
            assert_eq!(groups.len(), 2);
            let cohorts: Vec<_> = groups.iter().collect();
            assert_ne!(cohorts[0].identity().bytes(), cohorts[1].identity().bytes());
            for cohort in cohorts {
                assert_eq!(cohort.len(), 2);
                assert_eq!(
                    cohort
                        .members()
                        .iter()
                        .map(|row| row.0)
                        .collect::<BTreeSet<_>>(),
                    BTreeSet::from([0, 1])
                );
            }
        })
        .unwrap();
    world.close();
}
