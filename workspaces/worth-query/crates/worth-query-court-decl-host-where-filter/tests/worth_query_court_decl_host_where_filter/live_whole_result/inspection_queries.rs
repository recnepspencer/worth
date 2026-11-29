//! Installed Query read contracts for governed topology and entity history.
use super::{
    access::*,
    queries::{self, EmptyParams, EmptyParamsBinding, RowBinding, TaskRow},
    schema::*,
};
use worth_query_decl::facade::application_schema::fragment::select_field;
use worth_query_decl::facade::application_schema::fragment::RecordSelection;
use worth_query_decl::facade::application_schema::fragment::Registration;
use worth_query_decl::facade::{application_query::*, application_schema::*, *};
use worth_query_host::facade::primary_graph::*;

worth_query_disclosure_classification!(BoardInspectionDisclosure);
worth_query_disclosure_classification!(BoardHistoryDisclosure);
worth_query_portable_type!(EdgeSlot => "live-whole-result.inspection.dependency-slot.v1");
pub struct EdgeSlot;
pub const EDGE_SLOT: &str = "live-whole-result.inspection.dependency-slot.v1";
worth_query_structured_value_binding!(Nested for () { identity: "live-whole-result.inspection.nested.v1" });

macro_rules! inspection_read {
    ($query:ident, $intent:ident, $binding:ident, $input:ident, $id:literal, $name:literal, $scope:ident) => {
        worth_query_application_query!(pub $query for Schema, identity $id, parameters EmptyParamsBinding,
            result RowBinding, scope Project => "Project", name $name);
        #[derive(Clone, Debug, WorthValue)]
        pub struct $intent { pub project: String }
        fn $scope(input: $intent) -> String { input.project }
        worth_query_structured_value_binding!(pub $input for $intent { identity: $id });
        worth_query_query_binding!(pub $binding for $intent, schema Schema, identity $id,
            input $input, query $query,
            parameters EmptyParamsBinding => |_: &$intent| ApplicationQueryParameterSet::new(),
            result RowBinding, principal PrincipalBinding, mapping ExternalMapping,
            principal_entity Principal, principal_identity u64, identity_binding U64ApplicationValueBinding,
            scope ProjectKey, field select_field::<_, _, _, String, _, _>(Board, Project, ProjectFacts, "ProjectKey"), value $scope, limits results 64);
        impl WorthQueryApplicationProjection<Schema, $query> for TaskRow {
            fn project(row: &WorthQueryApplicationProjectionRow<'_, Schema, $query>) -> Result<Self, WorthQueryApplicationProjectionDenial> {
                Ok(Self {
                    key: row.field(queries::key())?, title: row.field(queries::title())?,
                    status: row.field(queries::status())?, due: row.optional_field(queries::due())?,
                })
            }
        }
    };
}
inspection_read!(
    Topology,
    TopologyIntent,
    TopologyBinding,
    TopologyInput,
    "board.topology.v1",
    "inspect_board_topology",
    topology_scope
);
inspection_read!(
    LimitedTopology,
    LimitedTopologyIntent,
    LimitedTopologyBinding,
    LimitedTopologyInput,
    "board.limited-topology.v1",
    "inspect_limited_board_topology",
    limited_topology_scope
);
inspection_read!(
    TaskHistorySubject,
    TaskHistoryIntent,
    TaskHistoryBinding,
    TaskHistoryInput,
    "board.history-subject.v1",
    "inspect_board_history_subject",
    history_scope
);

#[derive(Clone, Copy)]
pub struct TaskLineage;
worth_query_portable_type!(TaskLineage => "live-whole-result.inspection.lineage.v1");
impl ApplicationHistoryQueryBinding<Schema> for TaskLineage {
    type SubjectRead = TaskHistoryBinding;
    const IDENTITY: &'static str = "BoardTaskLineage";
}

type Relation<Q> = ApplicationQueryResultRelationRef<
    Q,
    EdgeSlot,
    Schema,
    BlockedBy,
    Task,
    Task,
    ForwardResultTraversal,
    ManyResults,
>;
fn dependencies<Q>() -> Relation<Q> {
    ApplicationQueryResultRelationRef::forward_many("dependencies", BlockedBy::reference())
}

fn definition<Q>(
    query: ApplicationQueryReference<Schema, Q, EmptyParams, TaskRow, Project>,
    edge_influence: Option<ApplicationQueryInfluenceContract>,
) -> ApplicationQueryDefinitionBuilder<Schema, Q, EmptyParams, TaskRow, Project>
where
    Q: ApplicationQueryMarkerIdentity<Schema, ResultBinding = RowBinding> + 'static,
{
    let all = ApplicationQueryInfluenceContract::permit_all();
    let mut disclosure = ApplicationQueryDisclosureContract::governed_by(
        BoardInspectionDisclosure,
        ReadBoard::reference(),
    )
    .use_field_by(
        select_field::<_, _, _, u64, _, _>(Board, Task, TaskFacts, "TaskKey"),
        tag(1),
        all.clone(),
    )
    .unwrap()
    .use_field_by(
        select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Title"),
        tag(1),
        all.clone(),
    )
    .unwrap()
    .use_field_by(
        select_field::<_, _, _, String, _, _>(Board, Task, TaskFacts, "Status"),
        tag(1),
        all.clone(),
    )
    .unwrap()
    .use_field_by(
        select_field::<_, _, _, <Due as RecordSelection>::Value, _, _>(
            Board, Task, TaskFacts, "Due",
        ),
        tag(1),
        all.clone(),
    )
    .unwrap()
    .disclose_field_by(queries::key::<Q>(), tag(1), all.clone())
    .disclose_field_by(queries::title::<Q>(), tag(1), all.clone())
    .disclose_field_by(queries::status::<Q>(), tag(1), all.clone())
    .disclose_optional_field_by(queries::due::<Q>(), tag(1), all.clone());
    let shape = ApplicationQueryResultShapeBuilder::<Schema, Q, Task, TaskRow, RowBinding>::new(
        Task::reference(),
    )
    .field(queries::key())
    .field(queries::title())
    .field(queries::status())
    .optional_field(queries::due());
    let shape = if let Some(edge_influence) = edge_influence {
        disclosure = disclosure
            .use_relation_by(
                BlockedBy::reference(),
                RelationDirection::Forward,
                tag(1),
                edge_influence,
            )
            .disclose_relation_by(dependencies::<Q>(), tag(1), all);
        shape.relation(
            dependencies(),
            ApplicationQueryResultShapeBuilder::<Schema, Q, Task, (), Nested>::new(
                Task::reference(),
            ),
        )
    } else {
        shape
    };
    ApplicationQueryDefinitionBuilder::declare(query)
        .root(Task::reference())
        .scope(Project::reference())
        .result_shape(shape.build())
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .requires_ability(ReadBoardRows::reference())
        .root_path(
            ApplicationQueryRootPath::from(Project::reference()).forward(Contains::reference()),
        )
        .order_by(queries::key(), ApplicationQueryOrderingDirection::Ascending)
}

pub struct InspectionQueries;
impl Registration<Schema> for InspectionQueries {
    fn register(
        builder: ApplicationSchemaDeclarationBuilder<Schema>,
    ) -> Result<ApplicationSchemaDeclarationBuilder<Schema>, ApplicationSchemaDeclarationDenial>
    {
        let mut disclosure = ApplicationQueryDisclosureContract::governed_by(
            BoardHistoryDisclosure,
            ReadBoard::reference(),
        );
        for facet in ApplicationHistoryMetadataFacet::ALL {
            disclosure = disclosure.disclose_history_metadata_by(
                ApplicationHistoryMetadataRef::<TaskLineage>::new(facet),
                tag(1),
                ApplicationQueryInfluenceContract::permit([facet.influence()]),
            );
        }
        let history = ApplicationHistoryQueryDefinition::<Schema, TaskLineage>::entity(
            Task::reference(),
            disclosure,
        )
        .aspect(
            worth_query_decl::facade::application_schema::fragment::aspect(Board, Task, TaskFacts),
            &builder,
        )
        .unwrap()
        .finish()
        .unwrap();
        Ok(builder
            .application_query(definition(
                Topology::reference(),
                Some(ApplicationQueryInfluenceContract::permit_all()),
            ))
            .application_query_binding::<TopologyBinding>()
            .application_query(definition(
                LimitedTopology::reference(),
                Some(ApplicationQueryInfluenceContract::permit([
                    ApplicationQueryObservableInfluence::RowPresence,
                ])),
            ))
            .application_query_binding::<LimitedTopologyBinding>()
            .application_query(definition(TaskHistorySubject::reference(), None))
            .application_query_binding::<TaskHistoryBinding>()
            .application_history_query(history))
    }
}
