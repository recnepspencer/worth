//! Retryable owner-side pending coupled-output durable retention queue.
use super::*;
use crate::domain_computation::primary_graph::{
    application_output_demand::WorthQueryAcceptedOutputCheckpointIdentity,
    WorthQueryOutputDemandDenial, WorthQueryOutputDemandDenialKind,
};

#[derive(Clone)]
pub struct PendingCoupledOutputRecord {
    pub commit: worth_foundational::facade::DurableCompositeCommitIdentity,
    pub branch: String,
    pub identity: WorthQueryAcceptedOutputCheckpointIdentity,
}

impl PendingCoupledOutputRecord {
    pub fn matches_slot(&self, other: &Self) -> bool {
        self.branch == other.branch
            && self.identity.producer == other.identity.producer
            && self.identity.scope == other.identity.scope
            && self.identity.source_partition == other.identity.source_partition
    }

    pub fn matches_exact(&self, other: &Self) -> bool {
        self.commit == other.commit && self.matches_slot(other)
    }
}

impl WorthQueryApplicationOutputLineage {
    /// Extract coupled member checkpoint identities from a committed World
    /// publication and enqueue them monotonically in owner custody before the
    /// commit answer is delivered to any caller.
    pub fn enqueue_coupled_outputs_from_committed(
        &mut self,
        commit: worth_foundational::facade::DurableCompositeCommitIdentity,
        branch: &str,
        committed: &WorthQueryPrimaryGraphCommittedApplication,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        self.enqueue_coupled_checkpoints(
            commit,
            branch,
            false,
            committed
                .publication_members()
                .filter(|member| member.is_coupled_member())
                .filter_map(|member| member.exact_output_settlement())
                .map(std::sync::Arc::as_ref),
        )
    }

    /// Enqueue coupled member checkpoint identities directly from their
    /// recorded settlement identities (used by both authored and settlement
    /// roots without requiring a root application receipt).
    pub fn enqueue_coupled_outputs_from_settlements<'a>(
        &mut self,
        commit: worth_foundational::facade::DurableCompositeCommitIdentity,
        branch: &str,
        settlements: impl IntoIterator<Item = &'a RecordedSettlementIdentity>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        self.enqueue_coupled_checkpoints(commit, branch, true, settlements)
    }

    fn enqueue_coupled_checkpoints<'a>(
        &mut self,
        commit: worth_foundational::facade::DurableCompositeCommitIdentity,
        branch: &str,
        retain_owned_origin: bool,
        settlements: impl IntoIterator<Item = &'a RecordedSettlementIdentity>,
    ) -> Result<(), WorthQueryOutputDemandDenial> {
        let mut pending = Vec::new();
        for settlement in settlements {
            let Some(output) = self.capture_checkpoint_output(settlement, false)? else {
                continue;
            };
            // Navigation can retain this publication after closing its authoring
            // occurrence. Native selection will admit it at the receiving head.
            if retain_owned_origin {
                self.index_owned_checkpoint(&output).map_err(|_| {
                    WorthQueryOutputDemandDenial::new(
                        WorthQueryOutputDemandDenialKind::RetainedBasisUnavailable,
                        "coupled owned output checkpoint",
                    )
                })?;
            }
            pending.push(PendingCoupledOutputRecord {
                commit,
                branch: branch.to_owned(),
                identity: output.checkpoint,
            });
        }
        self.enqueue_pending_coupled_outputs(pending);
        Ok(())
    }

    /// Keep every member of each original commit together until its frame is
    /// acknowledged. The durable ledger handles superseded slots across groups.
    pub fn enqueue_pending_coupled_outputs(&mut self, records: Vec<PendingCoupledOutputRecord>) {
        for record in records {
            if !self
                .pending_coupled
                .iter()
                .any(|entry| entry.matches_exact(&record))
            {
                self.pending_coupled.push(record);
            }
        }
    }

    pub fn peek_pending_coupled_group(&self) -> Vec<PendingCoupledOutputRecord> {
        let Some(first) = self.pending_coupled.first() else {
            return Vec::new();
        };
        self.pending_coupled
            .iter()
            .filter(|record| record.commit == first.commit && record.branch == first.branch)
            .cloned()
            .collect()
    }

    pub fn complete_pending_coupled_group(&mut self, completed: &[PendingCoupledOutputRecord]) {
        self.pending_coupled
            .retain(|record| !completed.iter().any(|item| record.matches_exact(item)));
    }

    pub fn has_pending_coupled_outputs(&self) -> bool {
        !self.pending_coupled.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain_computation::primary_graph::application_output_demand::WorthQueryAcceptedOutputCheckpointPosture;
    use worth_foundational::facade::{
        ApplicationBuildIdentity, DurableCompositeCommitIdentity, DurableWorldOwnerIdentity,
        HomeIdentity, WorldOwnerSlotIdentity,
    };
    use worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding;
    use worth_relational::facade::identity::{EntityId, PartitionId};
    use worth_relational::facade::mvcc::RequiredOutputProducingImplementation;

    fn record(
        owner: DurableWorldOwnerIdentity,
        ordinal: u64,
        producer: &str,
        key_byte: u8,
    ) -> PendingCoupledOutputRecord {
        PendingCoupledOutputRecord {
            commit: DurableCompositeCommitIdentity::from_recorded(owner, ordinal),
            branch: "main".to_owned(),
            identity: WorthQueryAcceptedOutputCheckpointIdentity {
                origin_commit: None,
                implementation: RequiredOutputProducingImplementation::new(
                    ApplicationBuildIdentity::parse("11111111-1111-1111-1111-111111111111")
                        .unwrap(),
                    [1; 32],
                ),
                producer: Arc::new(producer.to_owned()),
                posture: WorthQueryAcceptedOutputCheckpointPosture::StableReused,
                source: [2; 32],
                scope: WorthQueryOperationScopeEntityBinding::from_entity(EntityId::new(
                    PartitionId(1),
                    2,
                    3,
                )),
                source_partition: [7; 32],
                producer_dependency: None,
                idempotency_key: [key_byte; 32],
                roles: Arc::new(Vec::new()),
                producer_facts: None,
                producer_fact_wire_version: 0,
                metadata: None,
            },
        }
    }

    #[test]
    fn overlapping_settlements_keep_each_original_group_intact_until_acknowledged() {
        let home = HomeIdentity::from_observed_bytes([0x22; 16]).unwrap();
        let owner = DurableWorldOwnerIdentity::from_recorded(
            home,
            WorldOwnerSlotIdentity::from_recorded(1),
        );
        let mut lineage = WorthQueryApplicationOutputLineage::default();
        let first = record(owner, 5, "producer.a", 5);
        let second = record(owner, 5, "producer.b", 5);

        lineage.enqueue_pending_coupled_outputs(vec![first.clone(), second]);
        lineage.enqueue_pending_coupled_outputs(vec![record(owner, 7, "producer.a", 7)]);
        lineage.enqueue_pending_coupled_outputs(vec![first]);

        let group = lineage.peek_pending_coupled_group();
        assert_eq!(group.len(), 2);
        assert!(group.iter().all(|row| row.commit.ordinal() == 5));
        lineage.complete_pending_coupled_group(&group);

        let next = lineage.peek_pending_coupled_group();
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].commit.ordinal(), 7);
        assert_eq!(next[0].identity.idempotency_key, [7; 32]);
    }
}
