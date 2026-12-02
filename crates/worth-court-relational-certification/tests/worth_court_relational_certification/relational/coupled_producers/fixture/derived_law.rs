//! A world whose schema derives a relation with graph laws from a stored
//! `uses` relation, so each candidate pin projects the aggregate owner's
//! derived laws over the records the proposal changed.
use super::*;
use worth_foundational::facade::{AggregateDefinitionIdentity, AspectIdentity};
use worth_relational::facade::config::CrossContextPolicy;

/// The stored relation the derived relation reads.
pub const USES: KindId = KindId(9);
pub const COMPONENTS: AggregateDefinitionIdentity =
    AggregateDefinitionIdentity::from_bytes([19; 32]);

/// What a world adds to its schema and runtime beyond its aspects.
pub(super) struct Extra {
    pub(super) rule: Option<CustomInvariantRegistration>,
    derived_law: bool,
    coupled_reads: bool,
    aggregate_graph: Option<super::orbit::AggregateGraph>,
}
pub(super) const BARE: Extra = Extra {
    rule: None,
    derived_law: false,
    coupled_reads: false,
    aggregate_graph: None,
};
impl Extra {
    pub(super) fn aggregate_graph(graph: super::orbit::AggregateGraph) -> Self {
        Self {
            aggregate_graph: Some(graph),
            ..BARE
        }
    }

    pub(super) fn rule(rule: CustomInvariantRegistration) -> Self {
        Self {
            rule: Some(rule),
            derived_law: false,
            coupled_reads: false,
            aggregate_graph: None,
        }
    }
    pub(super) fn extend(
        &self,
        registry: RelationalSchemaRegistry,
        fixture: &AspectSchemaFixture,
    ) -> RelationalSchemaRegistry {
        if let Some(graph) = self.aggregate_graph {
            return super::orbit::register(registry, fixture, graph);
        }
        if !self.derived_law {
            return registry;
        }
        let (schema, version) = (fixture.schema_id.clone(), fixture.schema_version_id);
        let endpoints = EndpointKindContractDeclaration {
            contract_id: "uses:endpoints".into(),
            allowed_source_kinds: vec![KindId(1)],
            allowed_target_kinds: vec![KindId(1)],
            self_edges_allowed: false,
            cross_context_policy: CrossContextPolicy::AllowExplicit,
        };
        let registry = registry
            .register_relation_kind(RelationKindRegistration {
                kind_id: USES,
                kind_name: "uses".into(),
                schema_id: schema.clone(),
                schema_version_id: version,
                cross_context_policy: CrossContextPolicy::AllowExplicit,
                cascade_delete_policy: fixture.cascade_delete_policy,
                aspect_contract_declarations: Default::default(),
                relation_integrity: RelationIntegrityDeclarations::new(
                    vec![endpoints],
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                ),
            })
            .unwrap();
        let registry = registry
            .register_derived_relations(vec![DerivedRelationDefinitionParts {
                identity: DerivedRelationIdentity {
                    schema: schema.clone(),
                    version,
                    name: "used-by".into(),
                },
                from: KindId(1).into(),
                to: KindId(1).into(),
                nodes: vec![DerivedRelationNode::Stored {
                    relation: USES,
                    from: KindId(1),
                    to: KindId(1),
                }],
                laws: Some(DerivedRelationGraphLaws {
                    self_edges_allowed: false,
                    cross_context_policy: CrossContextPolicy::AllowExplicit,
                    cardinality: DerivedRelationCardinality::default(),
                    acyclic: false,
                    symmetric: false,
                    orbit: false,
                    same_partition_endpoints: false,
                    reaches_at_least: None,
                }),
            }])
            .unwrap();
        if !self.coupled_reads {
            return registry;
        }
        let descriptor = AggregateIdentityContractDeclaration {
            definition: COMPONENTS,
            source: AggregateIdentitySource::Components {
                relations: vec![USES],
            },
            member_kind: KindId(1),
            membership_kind: KindId(52),
            storage: AggregateIdentityStorage {
                aggregate_kind: KindId(50),
                lineage_kind: KindId(51),
                aggregate_aspect: AspectIdentity(5001),
                lineage_aspect: AspectIdentity(5002),
                projected: None,
            },
        };
        let registry =
            register_aggregate_identity_storage(registry, &schema, version, descriptor.storage)
                .unwrap();
        register_aggregate_membership(registry, &schema, version, descriptor).unwrap()
    }

    pub(super) fn managed_source(
        &self,
        registry: &RelationalSchemaRegistry,
    ) -> Option<ManagedIndexSourceProgram> {
        if !self.coupled_reads {
            return None;
        }
        let kind = registry.resolve_relation(USES).unwrap();
        let definition = registry
            .derived_relation(&DerivedRelationIdentity {
                schema: kind.schema_id,
                version: kind.schema_version_id,
                name: "used-by".into(),
            })
            .unwrap();
        Some(
            registry
                .bind_managed_index_source(&definition, vec![], vec![])
                .unwrap(),
        )
    }
}

impl World {
    /// An owned-source world whose schema derives `used-by` from `USES`
    /// under graph laws.
    pub fn with_derived_law(execution: &ExecutionRequest<'_, '_>) -> Self {
        let extra = Extra {
            rule: None,
            derived_law: true,
            coupled_reads: false,
            aggregate_graph: None,
        };
        Self::with_aspects(
            execution, true, true, false, false, false, extra, RETAIN, None,
        )
    }
}

impl World {
    pub fn with_coupled_graph_reads(execution: &ExecutionRequest<'_, '_>) -> Self {
        let extra = Extra {
            rule: None,
            derived_law: true,
            coupled_reads: true,
            aggregate_graph: None,
        };
        Self::with_aspects(
            execution, true, true, false, false, false, extra, RETAIN, None,
        )
    }
}
