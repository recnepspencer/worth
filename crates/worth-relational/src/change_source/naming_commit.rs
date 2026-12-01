//! The naming decisions carried by one retained canonical commit.

use crate::history::data::CommitId;
use crate::lineage::data::LineageEventRecord;
use crate::lineage::groups::CommittedGroupTransition;
use crate::runtime::RelationalRuntime;
use worth_execution::ExecutionRequest;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::CanonicalCommitEnvelopeBodyOwnerPort as _;
use worth_relational_lineage::internal_port::durability::naming::decode_group_lineage_frame;

/// A retained commit's entity, relation and aggregate naming decisions.
pub struct RelationalCommitNaming<'a> {
    pub events: &'a [LineageEventRecord],
    pub groups: Vec<CommittedGroupTransition>,
}

#[derive(Debug)]
pub enum RelationalCommitNamingDenial {
    Read(crate::execution::RelationalExecutionDenialCause),
    HistoryUnavailable,
    GroupFrameUnreadable,
}

impl RelationalRuntime {
    /// Read only the naming part of a retained commit's canonical envelope.
    pub fn with_commit_naming<T>(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        commit: CommitId,
        read: impl FnOnce(RelationalCommitNaming<'_>) -> T,
    ) -> Result<T, RelationalCommitNamingDenial> {
        use RelationalCommitNamingDenial as Denial;
        let envelope = self
            .history()
            .demand_commit_envelope(execution, commit)
            .map_err(Denial::Read)?
            .ok_or(Denial::HistoryUnavailable)?;
        let groups = decode_group_lineage_frame(envelope.published_lineage().group_lineage())
            .map_err(|_| Denial::GroupFrameUnreadable)?;
        Ok(read(RelationalCommitNaming {
            events: envelope.lineage_events(),
            groups,
        }))
    }
}
