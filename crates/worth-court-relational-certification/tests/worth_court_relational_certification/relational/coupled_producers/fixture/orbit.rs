//! A closed Native orbit on a member kind independent of producer ownership.
use super::*;
use worth_foundational::facade::{AggregateDefinitionIdentity, AspectIdentity};
use worth_relational::facade::config::CrossContextPolicy;

pub(crate) const MEMBER: KindId = KindId(60);
pub(crate) const NEXT: KindId = KindId(61);
pub(crate) const AGGREGATE: AggregateDefinitionIdentity =
    AggregateDefinitionIdentity::from_bytes([61; 32]);

#[derive(Clone, Copy)]
pub(crate) enum AggregateGraph {
    Orbit,
    Components,
    DerivedComponents,
    DerivedOrbit,
}

impl World {
    pub fn with_orbit(execution: &ExecutionRequest<'_, '_>) -> Self {
        Self::with_aggregate_graph(execution, AggregateGraph::Orbit)
    }

    pub fn with_aggregate_graph(
        execution: &ExecutionRequest<'_, '_>,
        graph: AggregateGraph,
    ) -> Self {
        Self::with_aspects(
            execution,
            true,
            true,
            false,
            false,
            false,
            Extra::aggregate_graph(graph),
            RETAIN,
        )
    }
}

pub(super) fn register(
    registry: RelationalSchemaRegistry,
    fixture: &AspectSchemaFixture,
    graph: AggregateGraph,
) -> RelationalSchemaRegistry {
    let schema = &fixture.schema_id;
    let version = fixture.schema_version_id;
    let registry = registry
        .register_entity_kind(EntityKindRegistration {
            kind_id: MEMBER,
            kind_name: "orbit-member".into(),
            schema_id: schema.clone(),
            schema_version_id: version,
            aspect_contract_declarations: Default::default(),
        })
        .unwrap()
        .register_relation_kind(RelationKindRegistration {
            kind_id: NEXT,
            kind_name: "orbit-successor".into(),
            schema_id: schema.clone(),
            schema_version_id: version,
            cross_context_policy: CrossContextPolicy::AllowExplicit,
            cascade_delete_policy: fixture.cascade_delete_policy,
            aspect_contract_declarations: Default::default(),
            relation_integrity: RelationIntegrityDeclarations::new(
                vec![EndpointKindContractDeclaration {
                    contract_id: "orbit-endpoints".into(),
                    allowed_source_kinds: vec![MEMBER],
                    allowed_target_kinds: vec![MEMBER],
                    self_edges_allowed: true,
                    cross_context_policy: CrossContextPolicy::AllowExplicit,
                }],
                vec![CardinalityContractDeclaration {
                    contract_id: "orbit-permutation".into(),
                    source_min: Some(1),
                    source_max: Some(1),
                    target_min: Some(1),
                    target_max: Some(1),
                    pair_min: None,
                    pair_max: None,
                    pair_min_semantics: PairMinimumSemantics::ObservedDirectedPairs,
                    minimum_enforcement: MinimumCardinalityEnforcement::CommitBoundary,
                }],
                vec![],
                vec![],
                vec![],
            ),
        })
        .unwrap();
    let derived = DerivedRelationIdentity {
        schema: schema.clone(),
        version,
        name: "aggregate-edges".into(),
    };
    let registry = if matches!(
        graph,
        AggregateGraph::DerivedComponents | AggregateGraph::DerivedOrbit
    ) {
        registry
            .register_derived_relations(vec![DerivedRelationDefinitionParts {
                identity: derived.clone(),
                from: MEMBER.into(),
                to: MEMBER.into(),
                nodes: vec![DerivedRelationNode::Stored {
                    relation: NEXT,
                    from: MEMBER,
                    to: MEMBER,
                }],
                laws: matches!(graph, AggregateGraph::DerivedOrbit).then_some(
                    worth_relational::facade::schema::DerivedRelationGraphLaws {
                        self_edges_allowed: true,
                        cross_context_policy: CrossContextPolicy::AllowExplicit,
                        cardinality: worth_foundational::facade::RelationCardinality::new(
                            Some(1),
                            Some(1),
                            Some(1),
                            Some(1),
                            None,
                            None,
                        ),
                        acyclic: false,
                        symmetric: false,
                        orbit: true,
                        same_partition_endpoints: false,
                        reaches_at_least: None,
                    },
                ),
            }])
            .unwrap()
    } else {
        registry
    };
    let descriptor = AggregateIdentityContractDeclaration {
        definition: AGGREGATE,
        source: match graph {
            AggregateGraph::Orbit => AggregateIdentitySource::Orbit(NEXT),
            AggregateGraph::DerivedOrbit => AggregateIdentitySource::DerivedOrbit {
                derived_orbit: derived,
            },
            AggregateGraph::Components => AggregateIdentitySource::Components {
                relations: vec![NEXT],
            },
            AggregateGraph::DerivedComponents => AggregateIdentitySource::DerivedComponents {
                derived_components: derived,
            },
        },
        member_kind: MEMBER,
        membership_kind: KindId(64),
        storage: AggregateIdentityStorage {
            aggregate_kind: KindId(62),
            lineage_kind: KindId(63),
            aggregate_aspect: AspectIdentity(6201),
            lineage_aspect: AspectIdentity(6301),
            projected: None,
        },
    };
    let registry =
        register_aggregate_identity_storage(registry, schema, version, descriptor.storage).unwrap();
    register_aggregate_membership(registry, schema, version, descriptor).unwrap()
}
