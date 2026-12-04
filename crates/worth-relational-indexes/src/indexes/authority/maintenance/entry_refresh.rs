use super::root_view::IndexRootView;
use super::{change_routing::ChangeRouting, join, ordering, work::MaintenanceWork};
use crate::branch::indexes::data::relation_join_index::RelationJoinIndexOwnerPort as _;
use crate::branch::indexes::data::DerivedIndexEntries;
use crate::contracts::indexes::data::definition::{DerivedIndexDefinition, DerivedIndexKind};
use crate::contracts::indexes::data::maintenance::DerivedIndexMaintenanceDenialKind;
pub fn empty_entries(
    kind: &DerivedIndexKind,
    work: &mut MaintenanceWork,
) -> Result<DerivedIndexEntries, DerivedIndexMaintenanceDenialKind> {
    use super::persistent_allocation::prepare_empty_map;
    use crate::branch::indexes::data::{
        RelatedEntityOrderingEntry, RelationJoinEntry, RelationJoinKey,
    };
    use crate::contracts::identity::data::{EntityId, RelationId};
    use crate::contracts::storage::data::authoritative_field_comparison_key::AuthoritativeFieldComparisonKey as Key;
    match kind {
        DerivedIndexKind::EntityField { .. } => {
            prepare_empty_map::<Key, EntityId>(work)?;
            Ok(DerivedIndexEntries::EntityField(Default::default()))
        }
        DerivedIndexKind::RelationField { .. } => {
            prepare_empty_map::<Key, RelationId>(work)?;
            Ok(DerivedIndexEntries::RelationField(Default::default()))
        }
        DerivedIndexKind::RelatedEntityOrdering { .. } => {
            prepare_empty_map::<EntityId, RelatedEntityOrderingEntry>(work)?;
            Ok(DerivedIndexEntries::RelatedEntityOrdering(
                Default::default(),
            ))
        }
        DerivedIndexKind::IncomingRelationFieldAggregate { .. } => {
            super::incoming_relation_aggregate::empty(work)
                .map(DerivedIndexEntries::IncomingRelationFieldAggregate)
        }
        DerivedIndexKind::RelationReachability { .. } => {
            super::relation_reachability::empty(work).map(DerivedIndexEntries::RelationReachability)
        }
        DerivedIndexKind::AuthorizationPathMaterialization(path) => {
            super::path_materialization::empty(path, work)
                .map(DerivedIndexEntries::AuthorizationPathMaterialization)
        }
        DerivedIndexKind::RelationJoin(_) => {
            prepare_empty_map::<RelationJoinKey, RelationJoinEntry>(work)?;
            let bytes = super::cold_projection::funding::tree_bytes::<(
                EntityId,
                im::OrdMap<EntityId, im::OrdSet<RelationId>>,
            )>(0)?
                + super::cold_projection::funding::tree_bytes::<(RelationId, (EntityId, EntityId))>(
                    0,
                )?;
            work.prepare(
                4,
                bytes * 2
                    + (worth_foundational::allocation_layout::arc_bytes::<
                        crate::branch::indexes::data::join_leg_state::JoinLegsState,
                    >()
                    .expect("sized Arc layout")) as u64,
            )?;
            Ok(DerivedIndexEntries::RelationJoin(
                crate::branch::indexes::data::relation_join_index::RelationJoinIndex::maintained(
                    Default::default(),
                    Default::default(),
                ),
            ))
        }
    }
}
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::RelationalDescriptiveTouch;

#[allow(clippy::too_many_arguments)]
pub(super) fn update_entries(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    definition: &DerivedIndexDefinition,
    entries: &mut DerivedIndexEntries,
    changes: &ChangeRouting,
    before: Option<&IndexRootView>,
    after: &IndexRootView,
    index_row_touches: Option<&mut Vec<RelationalDescriptiveTouch>>,
    work: &mut MaintenanceWork,
) -> Result<bool, DerivedIndexMaintenanceDenialKind> {
    match (&definition.kind, entries) {
        (
            DerivedIndexKind::RelatedEntityOrdering {
                relation_kind,
                parent_endpoint,
                child_kind,
                ordering,
            },
            DerivedIndexEntries::RelatedEntityOrdering(entries),
        ) => {
            let edits = work.counts().entry_edits;
            ordering::refresh(
                execution,
                entries,
                (*relation_kind, *parent_endpoint, *child_kind, ordering),
                changes,
                before,
                after,
                work,
            )?;
            Ok(work.counts().entry_edits != edits)
        }
        (
            kind @ DerivedIndexKind::IncomingRelationFieldAggregate { .. },
            DerivedIndexEntries::IncomingRelationFieldAggregate(entries),
        ) => {
            let contract = super::incoming_relation_aggregate::Contract::from_kind(kind)
                .expect("matched aggregate definition");
            super::incoming_relation_aggregate::refresh(
                execution,
                entries,
                contract,
                changes,
                (before, after),
                index_row_touches.map(|touches| (definition.index_id, touches)),
                work,
            )
        }
        (DerivedIndexKind::RelationJoin(join), DerivedIndexEntries::RelationJoin(entries)) => {
            join::refresh(execution, entries, *join, changes, before, after, work)
        }
        (
            kind @ DerivedIndexKind::RelationReachability { .. },
            DerivedIndexEntries::RelationReachability(entries),
        ) => {
            let contract =
                super::relation_reachability::Contract::from_kind(definition.index_id, kind)
                    .expect("matched reachability definition");
            super::relation_reachability::refresh(
                execution,
                entries,
                contract,
                changes,
                after,
                index_row_touches,
                work,
            )
        }
        (
            kind @ DerivedIndexKind::AuthorizationPathMaterialization(_),
            DerivedIndexEntries::AuthorizationPathMaterialization(entries),
        ) => {
            let contract =
                super::path_materialization::Contract::from_kind(definition.index_id, kind)
                    .expect("matched path materialization definition");
            super::path_materialization::refresh(
                execution,
                entries,
                contract,
                changes,
                after,
                index_row_touches,
                work,
            )
        }
        _ => Err(DerivedIndexMaintenanceDenialKind::GenerationKindMismatch(
            definition.index_id,
        )),
    }
}
