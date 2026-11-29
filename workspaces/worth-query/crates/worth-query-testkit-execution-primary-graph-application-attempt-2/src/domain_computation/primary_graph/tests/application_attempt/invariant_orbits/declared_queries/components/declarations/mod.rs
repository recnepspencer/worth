//! Component fixtures share installed bindings while varying only the disputed contract.
use worth_query_declaration::facade::application_schema::fragment::select_field;
use crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::declared_queries::components::*;

worth_query_declaration::worth_query_disclosure_classification!(ComponentQueryDisclosure);
pub fn path<S: OrbitModel>() -> ApplicationQueryRootPath<S, Node, Node> {
    ApplicationQueryRootPath::from(Node::reference()).forward_closure(Visible::reference())
}
pub fn builder<S, Q>(
    query: ApplicationQueryReference<S, Q, Parameters, NodeRow, Node>,
    disclosure: ApplicationQueryDisclosureContract,
) -> ApplicationQueryDefinitionBuilder<S, Q, Parameters, NodeRow, Node>
where
    S: OrbitModel,
    Q: ApplicationQueryMarkerIdentity<
            S,
            Scope = Node,
            ResultBinding = RowsBinding,
            ParameterBinding = ParametersBinding,
        > + 'static,
{
    ApplicationQueryDefinitionBuilder::declare(query)
        .root(Node::reference())
        .scope(Node::reference())
        .result_shape(
            ApplicationQueryResultShapeBuilder::<S, Q, Node, NodeRow, RowsBinding>::new(
                Node::reference(),
            )
            .field(key::<S, Q>())
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(disclosure)
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
}
pub fn disclosure<S: OrbitModel, Q: ApplicationQueryMarkerIdentity<S, Scope = Node> + 'static>(
    value: Option<u64>,
) -> ApplicationQueryDisclosureContract {
    disclosure_with_influence::<S, Q>(value, ApplicationQueryInfluenceContract::permit_all())
}
pub fn disclosure_with_influence<
    S: OrbitModel,
    Q: ApplicationQueryMarkerIdentity<S, Scope = Node> + 'static,
>(
    value: Option<u64>,
    influence: ApplicationQueryInfluenceContract,
) -> ApplicationQueryDisclosureContract {
    let contract = ApplicationQueryDisclosureContract::governed_by(
        ComponentQueryDisclosure,
        crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::declared_queries::capability::declarations::ReadOrbit::<S>::reference(),
    )
    .disclose_field_by(
        key::<S, Q>(),
        ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(0).unwrap(),
        ApplicationQueryInfluenceContract::forbid_all(),
    );
    match value {
        None => contract,
        Some(value) => contract.components_by(
            selection::<S, Q>(),
            ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(value).unwrap(),
            influence,
        ),
    }
}
pub fn declare<const O: bool>(
    schema: ApplicationSchemaDeclarationBuilder<OrbitSchema<O>>,
) -> ApplicationSchemaDeclarationBuilder<OrbitSchema<O>> {
    let public = ApplicationQueryDisclosureContract::public;
    let metadata = ApplicationQueryDefinitionBuilder::declare(Components::reference())
        .root(Node::reference())
        .scope(Node::reference())
        .result_shape(
            ApplicationQueryResultShapeBuilder::<
                OrbitSchema<O>,
                Components,
                Node,
                crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::declared_queries::metadata_only::Member,
                crate::domain_computation::primary_graph::tests::application_attempt::invariant_orbits::declared_queries::metadata_only::MemberBinding,
            >::new(Node::reference())
            .build(),
        )
        .cardinality(ApplicationQueryCardinality::Many)
        .disclosure(public())
        .basis_support(ApplicationQueryBasisSupport::current_and_pinned())
        .lanes(ApplicationQueryLaneEligibility::one_shot())
        .public()
        .root_path(path())
        .component_selection(selection::<OrbitSchema<O>, Components>());
    schema
        .application_query(metadata)
        .application_query(
            builder(Census::reference(), public())
                .root_path(path())
                .component_selection(selection::<OrbitSchema<O>, Census>()),
        )
        .application_query(
            builder(Of::reference(), public())
                .root_path(path())
                .component_selection(of::<OrbitSchema<O>>()),
        )
        .application_query(
            builder(Partial::reference(), public())
                .root_path(ApplicationQueryRootPath::from(Node::reference()))
                .component_selection(selection::<OrbitSchema<O>, Partial>()),
        )
        .application_query(
            builder(Empty::reference(), public())
                .root_path(
                    path()
                        .where_equal(
                            select_field::<OrbitRecords, Node, _, bool, _, _>(
                                OrbitRecords,
                                Node,
                                NodeData,
                                "Marked",
                            ),
                            ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(
                                true,
                            )
                            .unwrap(),
                        )
                        .expect("record field contract"),
                )
                .component_selection(selection::<OrbitSchema<O>, Empty>()),
        )
        .application_query(
            builder(
                Allowed::reference(),
                disclosure::<OrbitSchema<O>, Allowed>(Some(0)),
            )
            .root_path(path())
            .component_selection(selection::<OrbitSchema<O>, Allowed>()),
        )
        .application_query(
            builder(
                Omitted::reference(),
                disclosure::<OrbitSchema<O>, Omitted>(Some(1)),
            )
            .root_path(path())
            .component_selection(selection::<OrbitSchema<O>, Omitted>()),
        )
        .application_query(
            builder(
                Missing::reference(),
                disclosure::<OrbitSchema<O>, Missing>(None),
            )
            .root_path(path())
            .component_selection(selection::<OrbitSchema<O>, Missing>()),
        )
        .application_query(
            builder(
                GuardDenied::reference(),
                disclosure::<OrbitSchema<O>, GuardDenied>(Some(0)),
            )
            .root_path(
                path()
                    .where_equal(
                        select_field::<OrbitRecords, Node, _, bool, _, _>(
                            OrbitRecords,
                            Node,
                            NodeData,
                            "Marked",
                        ),
                        ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(true)
                            .unwrap(),
                    )
                    .expect("record field contract"),
            )
            .component_selection(selection::<OrbitSchema<O>, GuardDenied>()),
        )
        .application_query(
            builder(
                GuardAllowed::reference(),
                disclosure::<OrbitSchema<O>, GuardAllowed>(Some(0))
                    .use_field_by(
                        select_field::<OrbitRecords, Node, _, bool, _, _>(
                            OrbitRecords,
                            Node,
                            NodeData,
                            "Marked",
                        ),
                        ApplicationEncodedScalarValue::<U64ApplicationValueBinding>::try_new(0)
                            .unwrap(),
                        ApplicationQueryInfluenceContract::permit_all(),
                    )
                    .expect("record field contract"),
            )
            .root_path(
                path()
                    .where_equal(
                        select_field::<OrbitRecords, Node, _, bool, _, _>(
                            OrbitRecords,
                            Node,
                            NodeData,
                            "Marked",
                        ),
                        ApplicationEncodedScalarValue::<BoolApplicationValueBinding>::try_new(true)
                            .unwrap(),
                    )
                    .expect("record field contract"),
            )
            .component_selection(selection::<OrbitSchema<O>, GuardAllowed>()),
        )
        .application_query(
            builder(
                AggregateDenied::reference(),
                disclosure_with_influence::<OrbitSchema<O>, AggregateDenied>(
                    Some(0),
                    ApplicationQueryInfluenceContract::permit([
                        ApplicationQueryObservableInfluence::RowPresence,
                        ApplicationQueryObservableInfluence::Count,
                        ApplicationQueryObservableInfluence::Ordering,
                    ]),
                ),
            )
            .root_path(path())
            .component_selection(selection::<OrbitSchema<O>, AggregateDenied>()),
        )
        .application_query(
            builder(
                OrderingDenied::reference(),
                disclosure_with_influence::<OrbitSchema<O>, OrderingDenied>(
                    Some(0),
                    ApplicationQueryInfluenceContract::permit([
                        ApplicationQueryObservableInfluence::RowPresence,
                        ApplicationQueryObservableInfluence::Count,
                        ApplicationQueryObservableInfluence::Aggregate,
                    ]),
                ),
            )
            .root_path(path())
            .component_selection(selection::<OrbitSchema<O>, OrderingDenied>()),
        )
}
