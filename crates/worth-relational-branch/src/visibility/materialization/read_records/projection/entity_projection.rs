//! Exact-basis single-entity projection borrows the selected root's values.

mod selected_revisions;
use selected_revisions::SelectedEntityRevisions;

use worth_relational_contracts::internal_port::visibility::materialization::read_records::projection::projection_records::EntityProjectionRecordOwnerPort as _;
use crate::identity::data::EntityId;
use crate::visibility::snapshot_states::SnapshotStateBasis;

use super::{EntityProjectionRecord, ProjectionAspectScope, VisibilityProjectionView};

impl VisibilityProjectionView {
    pub(super) fn project_entity_record<T>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        scope: &ProjectionAspectScope,
        mut project: impl FnMut(
            EntityProjectionRecord<'_>,
        ) -> Result<
            Option<T>,
            crate::execution::denial_cause::RelationalExecutionDenialCause,
        >,
    ) -> Result<Option<T>, crate::execution::denial_cause::RelationalExecutionDenialCause> {
        let SnapshotStateBasis::Exact(_) = &self.basis else {
            // Historical reconstruction retains its own version-selection rules.
            let Some(record) = self.authoritative_entity_record(execution, entity)? else {
                return Ok(None);
            };
            return project(EntityProjectionRecord::new(
                &record,
                scope,
                self.entity_aspect_plan(record.kind.kind_id),
            ));
        };
        crate::execution::request_custody::check_request(execution)?;
        let demand;
        let partition = if let Some(region) = self
            .resident
            .as_ref()
            .and_then(|resident| resident.head_region(entity.partition_id))
        {
            execution.record_read_work(worth_execution::ReadWorkKind::RecordProbe);
            region
        } else {
            demand = self.demand_exact_record_lazy(
                execution,
                entity.partition_id,
                crate::storage::residency::RegionRecordLocus::entity(entity),
            )?;
            let Some(region) = demand.as_ref().and_then(|lease| lease.head_view()) else {
                self.mark_coupled_entity_unavailable(entity);
                return Ok(None);
            };
            region
        };
        let resolved = super::super::read_work::point(
            execution,
            || self.selected_entity_projection_from_head(partition, entity),
            |_| 0,
        )?;
        let Some(selected) = resolved else {
            self.mark_coupled_entity_unavailable(entity);
            return Ok(None);
        };
        selected.project(scope, &mut project)
    }

    /// Borrow one exact-root entity after its caller has admitted the keyed
    /// read. The caller owns that charge; request liveness is still checked
    /// before touching truth. Historical reconstruction uses the paid reader.
    pub fn entity_record_with_projection_scope_admitted<T, Stop>(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        entity: EntityId,
        scope: ProjectionAspectScope,
        mut admit_work: impl FnMut(u64) -> Result<(), Stop>,
        mut project: impl FnMut(EntityProjectionRecord<'_>) -> Option<T>,
    ) -> Result<
        Result<Option<T>, Stop>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        crate::execution::request_custody::check_request(execution)?;
        if !self.is_exact_basis() {
            return self
                .entity_record_with_projection_scope(execution, entity, scope, project)
                .map(Ok);
        }
        let lease = self.demand_exact_record_lazy(
            execution,
            entity.partition_id,
            crate::storage::residency::RegionRecordLocus::entity(entity),
        )?;
        if let Err(stop) = admit_work(super::super::read_prices::KEYED_RECORD) {
            return Ok(Err(stop));
        }
        let Some(partition) = lease.as_ref().and_then(|l| l.head_view()) else {
            self.mark_coupled_entity_unavailable(entity);
            return Ok(Ok(None));
        };
        let Some(selected) = self.selected_entity_projection_from_head(partition, entity) else {
            self.mark_coupled_entity_unavailable(entity);
            return Ok(Ok(None));
        };
        self.admit_entity_projection_scope(selected.kind.kind_id, &scope)?;
        Ok(Ok(
            selected.project(&scope, &mut |record| Ok(project(record)))?
        ))
    }

    fn selected_entity_projection_from_head<'a>(
        &'a self,
        partition: crate::storage::residency::RelationalRegionHeadView<'a>,
        entity: EntityId,
    ) -> Option<SelectedEntityProjection<'a>> {
        let root = self.basis.root()?;
        let slot = partition.entity_arena().get_slot(entity.slot_index())?;
        if !slot.is_live()
            || (!entity.generation.is_zero() && slot.generation() != entity.generation_value())
        {
            return None;
        }
        let kind = root
            .schema_authority()
            .registry()
            .entity_registration(slot.kind_id()?)
            .ok()?;
        let actual = EntityId::new(
            entity.partition_id,
            entity.local_slot_value(),
            slot.generation(),
        );
        let created = partition
            .entity_arena()
            .created_at_for_slot(entity.slot_index())
            .expect(/* Proof: The owner selects this slot from the same retained arena after existence and visibility admission; arena materialization installs its kind, extra and creation columns together. */ "visible entity slot has creation metadata");
        let aspect_plan = self.entity_aspect_plan(kind.kind_id);
        Some(SelectedEntityProjection {
            actual,
            slot,
            kind,
            created,
            aspect_plan,
            revisions: SelectedEntityRevisions {
                symbols: &self.symbols,
                revisions: partition
                    .entity_arena()
                    .field_revisions_at(entity.slot_index()),
                created,
            },
        })
    }
}

struct SelectedEntityProjection<'a> {
    actual: EntityId,
    slot: crate::storage::substrate::SlotView<'a, crate::storage::substrate::EntityRecordKind>,
    kind: &'a crate::schema::data::EntityKindRegistration,
    created: crate::identity::data::VersionId,
    aspect_plan: Option<&'a crate::schema::data::LoweredAspectContractPlan>,
    revisions: SelectedEntityRevisions<'a>,
}

impl SelectedEntityProjection<'_> {
    fn project<T>(
        self,
        scope: &ProjectionAspectScope,
        project: &mut impl FnMut(
            EntityProjectionRecord<'_>,
        ) -> Result<
            Option<T>,
            crate::execution::denial_cause::RelationalExecutionDenialCause,
        >,
    ) -> Result<Option<T>, crate::execution::denial_cause::RelationalExecutionDenialCause> {
        project(EntityProjectionRecord::from_selected_record(
            self.actual,
            self.slot.lifecycle(),
            self.slot.extra().authoritative_aspect_state(),
            self.kind,
            self.created,
            scope,
            self.aspect_plan,
            &self.revisions,
        ))
    }
}
