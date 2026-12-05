//! Verify the live entity kind and authorize the selected output identity.

use super::super::super::decision_plan::settled_reads;
use super::*;
use std::marker::PhantomData;
use worth_relational::facade::runtime::ProjectionAspectScope;
use worth_relational::facade::storage::RecordLifecycleState;

impl<'reader, 'runtime, Schema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<
        'reader,
        'runtime,
        Schema,
        Operation,
        MUTABLE,
    >
where
    Schema: ApplicationSchema,
{
    pub fn live_current_identity<Entity>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        role: &str,
        entity_id: worth_relational::facade::identity::EntityId,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, Entity>, WorthQueryCurrentOutputDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema> + OperationReads<Operation>,
    {
        let identity = self.project_live_identity::<Entity>(execution, role, entity_id)?;
        self.native_decision()
            .observe_entity_identity(identity.native_identity(), Entity::IDENTIFIER)
            .map_err(|denial| decision_plan_denial(denial.kind(), role))?;
        Ok(identity)
    }

    /// [`Self::live_current_identity`] for a read whose own entrance stated
    /// the declared-read bound, or whose reader decides no operation. The
    /// admitted contracts, when there are any, are still required.
    pub(in super::super::super) fn admitted_live_identity<Entity>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        role: &str,
        entity_id: worth_relational::facade::identity::EntityId,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, Entity>, WorthQueryCurrentOutputDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema>,
    {
        settled_reads::admit_entity(self.source_query, Entity::IDENTIFIER, entity_id)
            .map_err(|denial| decision_plan_denial(denial.kind(), role))?;
        let identity = self.project_live_identity::<Entity>(execution, role, entity_id)?;
        self.native_decision()
            .observe_entity_identity(identity.native_identity(), Entity::IDENTIFIER)
            .map_err(|denial| decision_plan_denial(denial.kind(), role))?;
        Ok(identity)
    }

    fn project_live_identity<Entity: ApplicationEntityMarkerIdentity<Schema>>(
        &mut self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        role: &str,
        entity_id: worth_relational::facade::identity::EntityId,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, Entity>, WorthQueryCurrentOutputDenial>
    {
        let view = self.reader.native.projection(self.reader.snapshot);
        let projected = view
            .map(|view| {
                view.entity_record_with_projection_scope(
                    execution,
                    entity_id,
                    ProjectionAspectScope::empty(),
                    |record| Some((record.kind_id(), record.lifecycle())),
                )
                .map_err(|cause| {
                    self.reader.native_read_stop.get_or_insert(cause);
                    WorthQueryCurrentOutputDenial::new(
                        WorthQueryCurrentOutputDenialKind::ExecutionRequest(cause),
                        role,
                    )
                })
            })
            .transpose()?
            .flatten()
            .filter(|(_, lifecycle)| *lifecycle == RecordLifecycleState::Live)
            .ok_or_else(|| {
                WorthQueryCurrentOutputDenial::new(
                    WorthQueryCurrentOutputDenialKind::OutputUnavailable,
                    role,
                )
            })?;
        let entity = self.reader.layout.entity_name(projected.0).ok_or_else(|| {
            WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::EntityMismatch,
                role,
            )
        })?;
        if entity != Entity::IDENTIFIER {
            return Err(WorthQueryCurrentOutputDenial::new(
                WorthQueryCurrentOutputDenialKind::EntityMismatch,
                role,
            ));
        }
        self.reader.realized_scope.record(entity_id);
        Ok(WorthQueryInvariantEntityIdentity {
            entity_id,
            kind: projected.0,
            entity: std::sync::Arc::from(entity),
            authority_identity: self.reader.authority_identity,
            phase: self
                .reader
                .native
                .candidate_identity()
                .map(|id| id.qualification()),
            _marker: PhantomData,
        })
    }
}
