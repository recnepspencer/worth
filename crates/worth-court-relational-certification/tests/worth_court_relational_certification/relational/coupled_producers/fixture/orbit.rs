//! A closed Native orbit on a member kind independent of producer ownership.
use super::*;
use worth_foundational::facade::{AggregateDefinitionIdentity, AspectIdentity};
use worth_relational::facade::config::CrossContextPolicy;

pub(crate) const MEMBER: KindId = KindId(60);
pub(crate) const NEXT: KindId = KindId(61);

impl World {
    pub fn with_orbit(execution: &ExecutionRequest<'_, '_>) -> Self {
        Self::with_aspects(
            execution,
            true,
            true,
            false,
            false,
            false,
            Extra::orbit(),
            RETAIN,
        )
    }
}

pub(super) fn register(
    registry: RelationalSchemaRegistry,
    fixture: &AspectSchemaFixture,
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
    let descriptor = AggregateIdentityContractDeclaration {
        definition: AggregateDefinitionIdentity::from_bytes([61; 32]),
        source: AggregateIdentitySource::Orbit(NEXT),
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
