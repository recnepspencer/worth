//! Author an exact region image without constructing a runtime.
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::storage::partition::adjacency::AdjacencySetFixturePort as _;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::slot_lifecycle::metadata::RecordArenaFixturePort as _;
use contracts::schema::data::{AspectBinding, EntityKindRegistration, RelationKindRegistration, RelationalSchemaRegistry, SchemaId, SchemaVersionId};
use worth_relational_branch::internal_port::branch::root::schema::RelationalBranchRootSchemaAuthority;
use contracts::config::data::policies::{AdjacencyBackend, AdjacencyPolicy, CascadeDeletePolicy, CrossContextPolicy};
use contracts::identity::data::record_ids::{EntityId, RelationId};
use contracts::identity::data::primitives::{KindId, PartitionId, VersionId};
use contracts::schema::data::aspect_contracts::declared_binding::DeclaredAspectContractBinding;
use contracts::schema::data::continuity::descriptor_versions::DescriptorSemanticsVersion;
use contracts::schema::data::aspect_contracts::kind_declarations::KindAspectContractDeclarations;
use worth_relational_storage::internal_port::storage::overlay::partition::PartitionState;
use worth_relational_storage::internal_port::storage::substrate::record_arena::arena::{EntityArena, RelationArena, SlotInit};
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::extra::{EntityExtra, RelationExtra};
use worth_relational_storage::internal_port::storage::substrate::record_arena::values::RelationEndpoints;
use contracts::symbols::data::string_interner::StringInterner;
use std::sync::Arc;
use worth_foundational::facade::{
    admit_authoritative_record_aspect_state, validate_aspect_value, AbsenceLaw, AspectContract,
    AspectContractRevision, AspectEvolutionPolicy, AspectIdentity, AspectKey, AspectValue,
    ContractValidationInput, FieldDeclaration, FieldKey, FieldRequirement, InternedString,
    ScalarAspectType, StructAspectShape, StructAspectValue,
};
use worth_proof::TransitionOutcome;

pub(crate) struct HistoryPartition {
    pub(crate) partition: PartitionState,
    pub(crate) entity: EntityId,
    pub(crate) relation: RelationId,
    pub(crate) schema: Arc<RelationalBranchRootSchemaAuthority>,
    pub(crate) symbols: StringInterner,
}

pub(crate) fn populated_partition() -> HistoryPartition {
    let fields = ["classification", "name", "source_document"].map(|field| {
        FieldDeclaration::new(
            FieldKey::new(field).unwrap(),
            ScalarAspectType::String,
            FieldRequirement::Required,
            AbsenceLaw::Required,
            AspectEvolutionPolicy::AdditiveFieldsAllowed,
        )
        .unwrap()
    });
    let contract = AspectContract::struct_aspect(
        AspectKey::new("name").unwrap(),
        AspectIdentity(1),
        AspectContractRevision(1),
        StructAspectShape::new(fields).unwrap(),
    );
    let partition_id = PartitionId::main();
    let entity_kind = KindId(1);
    let relation_kind = KindId(2);
    let entity = EntityId::new(partition_id, 0, 1);
    let relation = RelationId::new(partition_id, 0, 1);
    let schema_id = SchemaId("native-resident-history".into());
    let schema_version_id = SchemaVersionId(1);
    let registry = RelationalSchemaRegistry::new()
        .register_entity_kind(EntityKindRegistration {
            kind_id: entity_kind,
            kind_name: "entity".into(),
            schema_id: schema_id.clone(),
            schema_version_id,
            aspect_contract_declarations: KindAspectContractDeclarations::new(vec![
                DeclaredAspectContractBinding {
                    binding: AspectBinding::EntityField {
                        field: FieldKey::new("name").unwrap(),
                    },
                    contract: contract.clone(),
                },
            ]),
        })
        .unwrap()
        .register_relation_kind(RelationKindRegistration {
            kind_id: relation_kind,
            kind_name: "relation".into(),
            schema_id,
            schema_version_id,
            cross_context_policy: CrossContextPolicy::AllowExplicit,
            cascade_delete_policy: CascadeDeletePolicy::CascadeDeleteRelations,
            aspect_contract_declarations: Default::default(),
            relation_integrity: Default::default(),
        })
        .unwrap();
    let schema = RelationalBranchRootSchemaAuthority::capture(
        1,
        &registry,
        &registry.authority_snapshot(),
        DescriptorSemanticsVersion::default(),
        None,
    )
    .unwrap();
    let mut symbols = StringInterner::default();
    let mut partition = PartitionState {
        partition_id,
        adjacency_policy: AdjacencyPolicy {
            backend: AdjacencyBackend::CompressedFanoutAdjacency,
            small_degree_inline_capacity: 4,
        },
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(3),
        relation_arena: RelationArena::with_capacity(1),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    for (slot, label) in ["cold-first", "cold-target", "cold-other-target"]
        .into_iter()
        .enumerate()
    {
        partition
            .entity_arena
            .write_reserved_slot_for_test(
                SlotInit {
                    partition_id,
                    kind_id: entity_kind,
                    version_id: VersionId(1 + 4 * slot as u64),
                    extra: named_extra(&contract, &mut symbols, label),
                },
                slot,
                1,
            )
            .unwrap();
        partition
            .adjacency
            .ensure(slot, &partition.adjacency_policy);
        partition
            .reverse_adjacency
            .ensure(slot, &partition.adjacency_policy);
    }
    for (offset, label) in ["cold-second", "cold-third", "cold-fourth"]
        .into_iter()
        .enumerate()
    {
        partition
            .entity_arena
            .apply_extra_update_for_test(
                0,
                named_extra(&contract, &mut symbols, label),
                VersionId(2 + offset as u64),
            )
            .unwrap();
    }
    let mut previous_target = None;
    for (offset, slot) in [1, 2, 1].into_iter().enumerate() {
        let version = VersionId(10 + offset as u64);
        let target = EntityId::new(partition_id, slot as u64, 1);
        let extra = RelationExtra::from_unbudgeted_parts(
            Some(RelationEndpoints {
                source: entity,
                target,
            }),
            None,
        );
        if let Some(previous) = previous_target {
            partition
                .reverse_adjacency
                .get_mut(previous)
                .unwrap()
                .remove_adjacent_id_for_test(relation_kind, &relation);
            partition
                .relation_arena
                .apply_extra_update_for_test(0, extra, version)
                .unwrap();
        } else {
            partition
                .relation_arena
                .write_reserved_slot_for_test(
                    SlotInit {
                        partition_id,
                        kind_id: relation_kind,
                        version_id: version,
                        extra,
                    },
                    0,
                    1,
                )
                .unwrap();
            partition
                .adjacency
                .get_mut(0)
                .unwrap()
                .insert_adjacent_id_at_for_test(relation_kind, relation, version);
        }
        partition
            .reverse_adjacency
            .get_mut(slot)
            .unwrap()
            .insert_adjacent_id_at_for_test(relation_kind, relation, version);
        previous_target = Some(slot);
    }
    HistoryPartition {
        partition,
        entity,
        relation,
        schema,
        symbols,
    }
}

fn named_extra(contract: &AspectContract, symbols: &mut StringInterner, name: &str) -> EntityExtra {
    let fields = [
        ("classification", "native entity"),
        ("name", name),
        ("source_document", "checkpoint history"),
    ]
    .map(|(key, value)| {
        let symbol = symbols.intern(value).unwrap();
        (
            FieldKey::new(key).unwrap(),
            AspectValue::String(InternedString::Symbol(worth_foundational::facade::Symbol(
                symbol.0,
            ))),
        )
    });
    let value = StructAspectValue::from_sorted_fields(Box::new(fields)).unwrap();
    let TransitionOutcome::Success(value) =
        validate_aspect_value(contract, ContractValidationInput::Struct(value))
    else {
        panic!("valid string aspect")
    };
    let TransitionOutcome::Success(state) = admit_authoritative_record_aspect_state([value]) else {
        panic!("valid record aspect state")
    };
    EntityExtra::from_unbudgeted_parts(None, None, Some(state.into_parts().into_parts().0))
}

/// A one-partition placement fixture: `entities` rows (kind `rare` on
/// `rare_slots`, else `common`) and a hub slot 0 with `hub_edges` `link` edges.
#[cfg(test)]
pub(crate) fn hub_partition(
    entities: u64,
    hub_edges: u64,
    (common, rare, link): (u32, u32, u32),
    rare_slots: std::ops::Range<u64>,
) -> PartitionState {
    let id = PartitionId(1);
    let policy = AdjacencyPolicy {
        backend: AdjacencyBackend::CompressedFanoutAdjacency,
        small_degree_inline_capacity: 4,
    };
    let mut partition = PartitionState {
        partition_id: id,
        adjacency_policy: policy.clone(),
        relation_overlay_is_sparse: false,
        entity_arena: EntityArena::with_capacity(entities as usize),
        relation_arena: RelationArena::with_capacity(0),
        adjacency: Default::default(),
        reverse_adjacency: Default::default(),
    };
    for slot in 0..entities {
        let kind = if rare_slots.contains(&slot) {
            rare
        } else {
            common
        };
        let init = SlotInit {
            partition_id: id,
            kind_id: KindId::new(kind),
            version_id: VersionId(1 + slot),
            extra: EntityExtra::default(),
        };
        partition
            .entity_arena
            .write_reserved_slot_for_test(init, slot as usize, 1)
            .unwrap();
    }
    let hub = partition.adjacency.ensure(0, &policy);
    for relation in 0..hub_edges {
        let id = RelationId::new(id, relation, 1);
        hub.insert_adjacent_id_at_for_test(KindId::new(link), id, VersionId(1));
    }
    partition
}
