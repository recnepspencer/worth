use crate::facade::{
    RelationalBridgeSourceError, SnapshotReadSource, TruthSnapshotIdentity, TruthSnapshotReader,
};

use super::RuntimeBridgeRelationalSource;
use crate::relational_source::snapshot_reading::RuntimePublicationSnapshotReader;

impl RuntimeBridgeRelationalSource {
    pub(crate) fn writeback_snapshot_basis(
        &self,
        lease: &super::observation_bindings::RelationalBridgeObservationLease,
    ) -> Option<(
        worth_relational::facade::history::BranchId,
        worth_relational::facade::history::CommitId,
        worth_relational::facade::publication::PatchStreamPosition,
    )> {
        let selected = lease.resolve_for(&self.observation_bindings).ok()?;
        let commit = selected.observation.commit_id()?;
        let position = self.with_commit_touches(|feed| feed.position_of(commit))?;
        Some((selected.branch_id().clone(), commit, position))
    }

    pub(crate) fn snapshot_matches_branch(
        &self,
        identity: &TruthSnapshotIdentity,
        branch: &crate::facade::TruthBranchIdentity,
    ) -> Result<bool, RelationalBridgeSourceError> {
        let selected = self.observation_bindings.resolve(identity)?;
        Ok(branch.branch_id() == Some(selected.branch_id()))
    }

    pub(crate) fn retained_snapshot_matches_branch(
        &self,
        lease: &super::RelationalBridgeObservationLease,
        branch: &crate::facade::TruthBranchIdentity,
    ) -> Result<bool, RelationalBridgeSourceError> {
        let selected = lease.resolve_for(&self.observation_bindings)?;
        Ok(branch.branch_id() == Some(selected.branch_id()))
    }
}

impl SnapshotReadSource for RuntimeBridgeRelationalSource {
    fn native_attachment(self: std::sync::Arc<Self>) -> Option<std::sync::Arc<Self>> {
        Some(self)
    }

    fn open_snapshot(
        &self,
        identity: &TruthSnapshotIdentity,
        execution: worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Box<dyn TruthSnapshotReader>, RelationalBridgeSourceError> {
        execution
            .consult()
            .map_err(|denial| RelationalBridgeSourceError::execution_denied(denial.into()))?;

        let observation = self.observation_bindings.resolve(identity)?;
        Ok(Box::new(
            RuntimePublicationSnapshotReader::for_observation_authority(
                self.runtime.clone(),
                *identity,
                observation.observation,
                self.partition
                    .as_ref()
                    .map(|partition| partition.relational),
            ),
        ))
    }
}
