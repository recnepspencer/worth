//! Reuse exact admitted region DATA without demanding its covered bodies.
use super::*;
use contracts::history::data::coordinates::CommitId;
use contracts::identity::data::primitives::PartitionId;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_contracts::internal_port as contracts;

pub(super) struct CoveredRegions<'a> {
    /// Every member a base leaf names: durable in the destination's base.
    durable: std::collections::BTreeSet<
        worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
    >,
    rows: ExecutionOrderedMap<
        (CommitId, PartitionId, CanonicalDigestId),
        &'a RelationalCheckpointRegion,
    >,
}
impl<'a> CoveredRegions<'a> {
    pub(super) fn capture(
        base: Option<&'a crate::durability::checkpoint_admission::FrozenSelectedCaptureBase>,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Denial> {
        let mut rows = ExecutionOrderedMap::default();
        let mut durable = std::collections::BTreeSet::new();
        if let Some(base) = base {
            for root in &base.directory.manifest.roots {
                for leaf in &root.regions {
                    contracts::execution::request_custody::check_request(request)
                        .map_err(request_stop)?;
                    durable.extend(leaf.leaf_members());
                    // The current Complete producer emits flat Full histories.
                    // A layered history requires its retained DATA projection,
                    // rather than dropping any of its dependency members.
                    if !base
                        .directory
                        .history_members
                        .bases(leaf.history)
                        .is_empty()
                    {
                        continue;
                    }
                    rows.insert_cloned_native_for_request(
                        &(
                            root.commit_id,
                            leaf.partition_id,
                            CanonicalDigestId::new(root.schema_carrier_digest),
                        ),
                        &leaf,
                        *request,
                    )
                    .map_err(map_stop)?;
                }
            }
        }
        Ok(Self { durable, rows })
    }
    pub(super) fn get(
        &self,
        commit: CommitId,
        partition: PartitionId,
        schema: CanonicalDigestId,
    ) -> Option<&RelationalCheckpointRegion> {
        self.rows.get(&(commit, partition, schema)).copied()
    }
    pub(super) fn is_durable(
        &self,
        member: &worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator,
    ) -> bool {
        self.durable.contains(member)
    }
}
