//! Retain and select exact Signal state while keeping generation issuance monotonic.
use super::{
    durable_coordinates::SignalDurableCellCoordinates, SignalBranchCellState, SignalSnapshotId,
};
use crate::branch::{AdmittedSignalBranchBasis, SignalWorkspaceSelectionDenial as Denial};
use crate::logic::transaction::BranchState;
use std::sync::Mutex;
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};

struct RetainedPoint<D: Copy + Ord + std::fmt::Debug + 'static, I: Copy + Ord, T: Copy + Ord> {
    state: Mutex<Box<BranchState<D, I, T>>>,
    snapshot: Option<SignalSnapshotId>,
    restored: Option<SignalSnapshotId>,
    coordinates: Option<SignalDurableCellCoordinates>,
    _funding: Option<ExecutionMemoryReservation>,
}

impl<D, I, T> SignalBranchCellState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(in crate::branch::owner_services) fn retain_workspace_point(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        basis: &AdmittedSignalBranchBasis,
    ) -> Result<(), Denial> {
        if basis.0.workspace_point.get().is_none() {
            let charge = BranchState::<D, I, T>::durable_successor_framework_charge()
                .map_err(|_| Denial::Capacity)?;
            let funding = execution
                .reserve_retained_memory(charge.bytes())
                .map_err(|_| Denial::Capacity)?;
            let point = RetainedPoint {
                state: Mutex::new(self.state.stage_durable_successor()),
                snapshot: self.handle.head_snapshot_id,
                restored: self.restore_snapshot_id,
                coordinates: self.durable_coordinates.clone(),
                _funding: funding,
            };
            let _ = basis.0.workspace_point.set(Box::new(point));
        }
        Ok(())
    }

    pub(in crate::branch::owner_services) fn prepare_workspace_selection(
        target: &AdmittedSignalBranchBasis,
    ) -> Result<impl FnOnce(&mut Self) + use<D, I, T>, Denial> {
        let point = target
            .0
            .workspace_point
            .get()
            .and_then(|point| point.downcast_ref::<RetainedPoint<D, I, T>>())
            .ok_or(Denial::RetainedPointUnavailable)?;
        let mut retained = point.state.lock().map_err(|_| Denial::Capacity)?;
        let state = retained.stage_durable_successor();
        let (snapshot, restored, coordinates) =
            (point.snapshot, point.restored, point.coordinates.clone());
        let generation = target.observation().generation().get();
        Ok(move |cell: &mut Self| {
            cell.state = *state;
            cell.handle.head_snapshot_id = snapshot;
            cell.restore_snapshot_id = restored;
            cell.head_generation = generation;
            cell.conditional_execution_basis = None;
            cell.durable_coordinates = coordinates;
        })
    }
}

impl<D, I, T> SignalBranchCellState<D, I, T>
where
    D: Copy + Ord + std::fmt::Debug + Send + Sync + 'static,
    I: Copy + Ord + Send + Sync + 'static,
    T: Copy + Ord + Send + Sync + 'static,
{
    pub(in crate::branch::owner_services) fn retain_readmitted_workspace_point(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        target: &AdmittedSignalBranchBasis,
        definition: &crate::durability::SignalDefinitionTransitionArtifact,
        vocabulary: &crate::durability::SignalDurableTierVocabulary<T>,
    ) -> Result<(), Denial> {
        let point = target
            .0
            .recorded_workspace_point
            .get()
            .ok_or(Denial::RetainedPointUnavailable)?;
        let descriptor = point.descriptor();
        let bindings =
            crate::data::graph::SignalGraphInstallationBindings::capture(self.state.graph());
        let (graph, _) = bindings
            .readmit(execution, &definition.authored_image())
            .map_err(|_| Denial::Capacity)?
            .into_parts();
        let config = crate::logic::transaction::SignalRuntimeConfig::readmit_authored_image(
            execution,
            &definition.authored_runtime_image(),
            &graph,
            vocabulary,
        )
        .map_err(|_| Denial::Capacity)?;
        let snapshot = descriptor
            .snapshot()
            .map(|id| SignalSnapshotId(id.ordinal()));
        let mut handle = self.handle.clone();
        handle.head_snapshot_id = snapshot;
        let state = BranchState::<D, I, T>::readmit_authored(
            graph,
            config,
            &handle,
            self.state.checkpoint().policy().clone(),
        );
        let restored = target
            .observation()
            .target()
            .as_basis()
            .and_then(|target| target.restore_snapshot_id())
            .map(SignalSnapshotId);
        let charge = BranchState::<D, I, T>::durable_successor_framework_charge()
            .map_err(|_| Denial::Capacity)?;
        let funding = execution
            .reserve_retained_memory(charge.bytes())
            .map_err(|_| Denial::Capacity)?;
        let _ = target.0.workspace_point.set(Box::new(RetainedPoint {
            state: Mutex::new(state),
            snapshot,
            restored,
            coordinates: Some(SignalDurableCellCoordinates::from_point(point)),
            _funding: funding,
        }));
        Ok(())
    }
}
