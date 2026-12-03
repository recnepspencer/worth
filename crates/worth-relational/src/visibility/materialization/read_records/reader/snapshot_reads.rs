use super::context::VisibilityReadContext;
use crate::query::data::QueryPlanContextId;
use crate::snapshots::data::{SnapshotHandle, SnapshotInspectionSummary, SnapshotReadPolicy};
use crate::visibility::cache_state::materialize_historical_visibility;
use crate::visibility::snapshot_read_view::RelationalReadView;
use crate::visibility::snapshot_states::{
    read_view_from_snapshot_state,
    resolution::{
        resolve_snapshot_basis, resolve_snapshot_handle, resolve_snapshot_inspection,
        resolve_snapshot_state,
    },
};
use worth_relational_branch::internal_port::mvcc::observation::RelationalBranchObservationOwnerPort as _;
use worth_relational_branch::internal_port::snapshots::data::SnapshotHandleFieldsPort as _;
use worth_relational_branch::internal_port::visibility::snapshot_read_view::RelationalReadViewFieldsPort as _;

impl<'runtime> VisibilityReadContext<'runtime> {
    pub fn inspect_snapshot(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        handle: &SnapshotHandle,
    ) -> Result<
        Option<SnapshotInspectionSummary>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        crate::execution::request_custody::check_request(execution)?;
        let summary = resolve_snapshot_inspection(self.runtime, handle);
        crate::execution::request_custody::check_request(execution)?;
        Ok(summary)
    }

    /// A snapshot read requires the caller's borrowed execution custody.
    /// ```compile_fail,E0061
    /// use worth_relational::facade::{runtime::RelationalRuntime, snapshots::SnapshotHandle};
    /// use worth_execution::ExecutionRequest;
    /// fn read(runtime: &RelationalRuntime, snapshot: &SnapshotHandle, request: &ExecutionRequest<'_, '_>) {
    ///     let _ = runtime.read_truth().read_snapshot(snapshot);
    /// }
    /// ```
    /// ```
    /// use worth_relational::facade::{runtime::RelationalRuntime, snapshots::SnapshotHandle};
    /// use worth_execution::ExecutionRequest;
    /// fn read(runtime: &RelationalRuntime, snapshot: &SnapshotHandle, request: &ExecutionRequest<'_, '_>) {
    ///     let _ = runtime.read_truth().read_snapshot(snapshot, request);
    /// }
    /// ```
    pub fn read_snapshot(
        &self,
        handle: &SnapshotHandle,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<RelationalReadView>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        // One read residency admits every region before pins are assembled
        // and serves the materialization that reads them.
        let resolved = resolve_snapshot_state(self.runtime, handle, |basis| {
            basis
                .projection_root()
                .demand_all_full(execution, &self.runtime.services.symbols)
        })
        .map_err(crate::execution::denial_cause::RelationalExecutionDenialCause::from)?;
        super::super::read_work::metered_with_memory(
            execution,
            |context, memory| {
                let Some(resolved) = resolved.as_ref() else {
                    return Ok(None);
                };
                if resolved
                    .state
                    .basis
                    .root()
                    .is_some_and(|root| root.has_materialization_unavailable())
                {
                    return Ok(None);
                }
                read_view_from_snapshot_state(
                    self.runtime.snapshot_record_read_inputs(),
                    &resolved.state,
                    &resolved.handle,
                    &mut |units| context.checkpoint(units),
                    memory,
                )
                .map(Some)
            },
            |answer| {
                answer
                    .as_ref()
                    .ok()
                    .and_then(Option::as_ref)
                    .map_or(0, read_view_bytes)
            },
        )?
    }

    pub(crate) fn read_version(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        version_id: crate::identity::data::VersionId,
    ) -> Result<RelationalReadView, crate::execution::denial_cause::RelationalExecutionDenialCause>
    {
        self.try_read_version(execution, version_id)?.map_err(
            crate::execution::denial_cause::RelationalExecutionDenialCause::HistoricalVisibility,
        )
    }

    /// Read a retained version with request-funded Full materialization.
    /// Absence of a retained historical basis remains a typed inner refusal.
    pub fn try_read_version(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        version_id: crate::identity::data::VersionId,
    ) -> Result<
        Result<RelationalReadView, crate::visibility::snapshot_states::HistoricalVisibilityDenial>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        let state = materialize_historical_visibility(execution, self.runtime, version_id, true)?;
        let Some(state) = state else {
            return Ok(Err(crate::visibility::cache_state::historical_basis_for_retained_version(self.runtime, version_id).err().unwrap_or(crate::visibility::snapshot_states::HistoricalVisibilityDenial::CertificationReconstructionRequired)));
        };
        let view = super::super::read_work::metered_with_memory(
            execution,
            |context, memory| {
                read_view_from_snapshot_state(
                    self.runtime.snapshot_record_read_inputs(),
                    &state,
                    &state.handle,
                    &mut |units| context.checkpoint(units),
                    memory,
                )
            },
            |answer| answer.as_ref().map_or(0, read_view_bytes),
        )??;
        Ok(Ok(view))
    }

    pub fn query_plan_context(&self, handle: &SnapshotHandle) -> Option<QueryPlanContextId> {
        let (snapshot, basis) =
            crate::visibility::snapshot_states::resolution::resolve_snapshot_binding(
                self.runtime,
                handle,
            )?;
        self.query_plan_context_at_basis(&snapshot, &basis)
    }

    pub(super) fn query_plan_context_at_basis(
        &self,
        snapshot: &SnapshotHandle,
        basis: &crate::history::retention::VisibilitySnapshotBasis,
    ) -> Option<QueryPlanContextId> {
        if basis.projection_root().has_materialization_unavailable() {
            return None;
        }
        let root = basis.projection_root();
        let (schema_version, descriptor_semantics_version, evidence_basis) =
            root.query_schema_context();
        Some(QueryPlanContextId {
            runtime_instance_id: self.runtime.runtime_instance_id(),
            snapshot_id: (*snapshot.owner_snapshot_id()),
            version_id: (*snapshot.owner_version_id()),
            schema_version,
            descriptor_semantics_version,
            evidence_basis,
        })
    }

    /// Read the immutable root carried by one owner-admitted observation.
    pub fn read_observation(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        observation: &crate::mvcc::observation::RelationalBranchObservation,
    ) -> Result<
        Result<RelationalReadView, crate::branch::basis_denial::RelationalBranchBasisDenial>,
        crate::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        crate::execution::request_custody::check_request(execution)?;
        if let Err(denial) = self.require_local_observation(observation) {
            return Ok(Err(denial));
        }

        if observation
            .selected_root()
            .has_materialization_unavailable()
        {
            return Ok(Err(
                crate::branch::basis_denial::RelationalBranchBasisDenial::MaterializationUnavailable,
            ));
        }
        // Pins derive from Full partitions, so this read's residency admits
        // every region before they are assembled and while they are read.
        let basis =
            crate::history::retention::VisibilitySnapshotBasis::from_observation(observation);
        basis
            .projection_root()
            .demand_all_full(execution, &self.runtime.services.symbols)
            .map_err(crate::execution::denial_cause::RelationalExecutionDenialCause::from)?;
        let state = basis.build_visibility_state(
            self.runtime.runtime_instance_id(),
            crate::snapshots::data::SnapshotId(0),
            SnapshotReadPolicy::ImmutablePinnedNoLazyMutation,
        );
        let view = super::super::read_work::metered_with_memory(
            execution,
            |context, memory| {
                read_view_from_snapshot_state(
                    self.runtime.snapshot_record_read_inputs(),
                    &state,
                    &state.handle,
                    &mut |units| context.checkpoint(units),
                    memory,
                )
            },
            |answer| answer.as_ref().map_or(0, read_view_bytes),
        )??;
        Ok(Ok(view))
    }

    /// Schema version carried by the observation's selected canonical root.
    pub fn observation_schema_version(
        &self,
        observation: &crate::mvcc::observation::RelationalBranchObservation,
    ) -> Result<
        crate::schema::data::SchemaVersionId,
        crate::branch::basis_denial::RelationalBranchBasisDenial,
    > {
        self.require_local_observation(observation)?;
        Ok(observation
            .selected_root()
            .schema_authority()
            .schema_version())
    }

    /// Observe the schema version carried by the exact canonical snapshot
    /// basis. This is descriptive read evidence and grants no schema or
    /// publication authority.
    pub fn snapshot_schema_version(
        &self,
        handle: &SnapshotHandle,
    ) -> Option<crate::schema::data::SchemaVersionId> {
        let basis = resolve_snapshot_basis(self.runtime, handle)?;
        Some(basis.projection_root().schema_authority().schema_version())
    }

    pub(super) fn resolved_snapshot_handle(
        &self,
        handle: &SnapshotHandle,
    ) -> Option<SnapshotHandle> {
        resolve_snapshot_handle(self.runtime, handle)
    }

    fn require_local_observation(
        &self,
        observation: &crate::mvcc::observation::RelationalBranchObservation,
    ) -> Result<(), crate::branch::basis_denial::RelationalBranchBasisDenial> {
        if observation.identity().runtime_instance_id() != self.runtime.runtime_instance_id() {
            return Err(
                crate::branch::basis_denial::RelationalBranchBasisDenial::ForeignRuntime {
                    expected_runtime_instance_id: self.runtime.runtime_instance_id(),
                    actual_runtime_instance_id: observation.identity().runtime_instance_id(),
                },
            );
        }
        Ok(())
    }
}

fn read_view_bytes(view: &RelationalReadView) -> u64 {
    super::super::read_footprint::entities(view.owner_entities())
        .saturating_add(super::super::read_footprint::relations(
            view.owner_relations(),
        ))
        .saturating_add((*view.owner_snapshot()).owner_branch_id().0.capacity() as u64)
}
