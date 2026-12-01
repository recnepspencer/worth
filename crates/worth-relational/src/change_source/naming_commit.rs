//! The naming decisions carried by one retained canonical commit.

use super::{RelationalObservationReadDenial, RelationalPersistentNameReadDenial};
use crate::history::data::CommitId;
use crate::lineage::data::LineageEventRecord;
use crate::lineage::groups::CommittedGroupTransition;
use crate::runtime::RelationalRuntime;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;
use worth_relational_lineage::internal_port::durability::naming::decode_group_lineage_frame;

impl RelationalRuntime {
    /// Read only the naming part of a retained commit's canonical envelope.
    pub fn with_commit_naming<T>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: CommitId,
        read: impl FnOnce(&[LineageEventRecord], Vec<CommittedGroupTransition>) -> T,
    ) -> Result<T, RelationalPersistentNameReadDenial> {
        use RelationalPersistentNameReadDenial as Denial;
        let envelope = self
            .history()
            .demand_commit_envelope(execution, commit)
            .map_err(|cause| {
                Denial::Observation(RelationalObservationReadDenial::Execution(cause))
            })?
            .ok_or(Denial::NamingHistoryUnavailable)?;
        let groups = decode_group_lineage_frame(envelope.published_lineage().group_lineage())
            .map_err(|_| Denial::GroupStateUnavailable)?;
        Ok(read(envelope.lineage_events(), groups))
    }
}
