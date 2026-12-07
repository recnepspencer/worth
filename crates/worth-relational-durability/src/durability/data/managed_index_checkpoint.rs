//! `CHK32` managed-index checkpoint entries: each artifact's identity, which
//! a reader can match without any member read, and the bounded chunk members
//! whose ordered payloads together encode it.
use serde::{Deserialize, Serialize};
use worth_relational_branch::internal_port::validation::candidate_source::image::checkpoint::ManagedIndexCheckpointPosition;
use worth_relational_contracts::internal_port::identity::data::EntityId;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;

/// One managed-index checkpoint artifact. `chunks` is never empty; their
/// frame payloads, concatenated in order, are the artifact's encoding, whose
/// identity must equal this entry's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationalManagedIndexCheckpointEntry {
    pub program: [u8; 32],
    pub scope: EntityId,
    pub position: ManagedIndexCheckpointPosition,
    pub chunks: Vec<RelationalDurableMemberLocator>,
}

impl RelationalManagedIndexCheckpointEntry {
    /// The identity under which one capture keeps at most one artifact.
    pub(crate) fn key(&self) -> ([u8; 32], EntityId, [u8; 32]) {
        (self.program, self.scope, self.position.branch_lineage)
    }
}
