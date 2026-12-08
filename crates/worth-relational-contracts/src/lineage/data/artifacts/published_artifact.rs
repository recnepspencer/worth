use serde::{Deserialize, Serialize};

use crate::history::data::coordinates::BranchId;
use crate::identity::data::{LineageId, RelationId};
use crate::lineage::data::LineageEventRecord;

use super::digest_basis::{
    decision_log_digest_basis_from_parts, event_batch_digest_basis_from_parts,
};
use super::{
    LineageArtifactCounters, LineageDecisionLogDigestBasis, LineageDecisionRecord,
    LineageDigestBasis, LineageEventBatchDigestBasis,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishedLineageArtifact {
    branch_id: BranchId,
    lineage_event_ids: Vec<u64>,
    lineage_events: Vec<LineageEventRecord>,
    lineage_decision_log: Vec<LineageDecisionRecord>,
    digest_basis: LineageDigestBasis,
    counters: LineageArtifactCounters,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    relation_lineages: Vec<(RelationId, LineageId)>,
    /// Canonical group lineage frame (`durability::naming` group codec).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    group_lineage: Vec<u8>,
    /// `None` for journals written before retirement claims were recorded,
    /// or commits with no retirements. An empty list records ordinary deletes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retirement_claim_event_ids: Option<Vec<u64>>,
}

impl PublishedLineageArtifact {
    pub(super) fn new(
        branch_id: BranchId,
        lineage_event_ids: Vec<u64>,
        lineage_events: Vec<LineageEventRecord>,
        lineage_decision_log: Vec<LineageDecisionRecord>,
        digest_basis: LineageDigestBasis,
        counters: LineageArtifactCounters,
    ) -> Self {
        Self {
            branch_id,
            lineage_event_ids,
            lineage_events,
            lineage_decision_log,
            digest_basis,
            counters,
            relation_lineages: Vec::new(),
            group_lineage: Vec::new(),
            retirement_claim_event_ids: None,
        }
    }

    pub(super) fn with_group_lineage(mut self, group_lineage: Vec<u8>) -> Self {
        self.group_lineage = group_lineage;
        self
    }

    /// This commit's canonical group lineage frame; empty when it has none.
    pub fn group_lineage(&self) -> &[u8] {
        &self.group_lineage
    }

    pub(super) fn with_relation_lineages(
        mut self,
        relation_lineages: Vec<(RelationId, LineageId)>,
    ) -> Self {
        self.relation_lineages = relation_lineages;
        self
    }

    pub fn relation_lineages(&self) -> &[(RelationId, LineageId)] {
        &self.relation_lineages
    }

    pub fn branch_id(&self) -> &BranchId {
        &self.branch_id
    }

    pub fn lineage_event_ids(&self) -> &[u64] {
        &self.lineage_event_ids
    }

    pub fn lineage_events(&self) -> &[LineageEventRecord] {
        &self.lineage_events
    }

    pub(super) fn with_retirement_claim_event_ids(mut self, event_ids: Option<Vec<u64>>) -> Self {
        self.retirement_claim_event_ids = event_ids;
        self
    }

    pub fn retirement_claim_event_ids(&self) -> Option<&[u64]> {
        self.retirement_claim_event_ids.as_deref()
    }

    pub fn has_valid_retirement_claim_event_ids(&self) -> bool {
        let Some(claims) = self.retirement_claim_event_ids() else {
            return true;
        };
        let mut claims = claims.iter().copied().peekable();
        let mut has_retirement = false;
        for event in self.lineage_events() {
            if event.kind() == crate::lineage::data::LineageEventKind::Retire {
                has_retirement = true;
                if claims.peek() == Some(&event.event_id()) {
                    claims.next();
                }
            }
        }
        has_retirement && claims.peek().is_none()
    }

    /// Historical envelopes have no claim provenance to compare. Their
    /// complete canonical effects still have to match replay.
    pub fn matches_replayed(&self, replayed: &Self) -> bool {
        self.same_effect(replayed)
            && self
                .retirement_claim_event_ids()
                .is_none_or(|recorded| replayed.retirement_claim_event_ids() == Some(recorded))
    }

    pub fn same_effect(&self, other: &Self) -> bool {
        let Self {
            branch_id,
            lineage_event_ids,
            lineage_events,
            lineage_decision_log,
            digest_basis,
            counters,
            relation_lineages,
            group_lineage,
            retirement_claim_event_ids: _,
        } = self;
        *branch_id == other.branch_id
            && *lineage_event_ids == other.lineage_event_ids
            && *lineage_events == other.lineage_events
            && *lineage_decision_log == other.lineage_decision_log
            && *digest_basis == other.digest_basis
            && *counters == other.counters
            && *relation_lineages == other.relation_lineages
            && *group_lineage == other.group_lineage
    }

    pub fn lineage_decision_log(&self) -> &[LineageDecisionRecord] {
        &self.lineage_decision_log
    }

    pub fn decisions_for_event_id(
        &self,
        event_id: u64,
    ) -> impl Iterator<Item = &LineageDecisionRecord> {
        self.lineage_decision_log
            .iter()
            .filter(move |decision| decision.event_id() == Some(event_id))
    }

    pub fn digest_basis(&self) -> &LineageDigestBasis {
        &self.digest_basis
    }

    pub fn event_batch_digest_basis(&self) -> &LineageEventBatchDigestBasis {
        self.digest_basis.event_batch()
    }

    pub fn decision_log_digest_basis(&self) -> &LineageDecisionLogDigestBasis {
        self.digest_basis.decision_log()
    }

    pub fn observed_event_batch_digest_basis(&self) -> LineageEventBatchDigestBasis {
        event_batch_digest_basis_from_parts(
            &self.branch_id,
            &self.lineage_event_ids,
            &self.lineage_events,
        )
    }

    pub fn observed_decision_log_digest_basis(&self) -> LineageDecisionLogDigestBasis {
        decision_log_digest_basis_from_parts(&self.branch_id, &self.lineage_decision_log)
    }

    pub fn counters(&self) -> LineageArtifactCounters {
        self.counters
    }

    pub fn has_authority_content(&self) -> bool {
        !self.lineage_events.is_empty()
            || !self.lineage_decision_log.is_empty()
            || !self.group_lineage.is_empty()
    }

    pub fn owned_retained_bytes(&self) -> u64 {
        self.branch_id
            .0
            .capacity()
            .try_into()
            .unwrap_or(u64::MAX)
            .saturating_add(vector_capacity_bytes(&self.lineage_event_ids))
            .saturating_add(vector_capacity_bytes(&self.lineage_events))
            .saturating_add(vector_capacity_bytes(&self.lineage_decision_log))
            .saturating_add(vector_capacity_bytes(&self.group_lineage))
            .saturating_add(
                self.retirement_claim_event_ids
                    .as_ref()
                    .map_or(0, vector_capacity_bytes),
            )
    }

    pub(crate) fn lineage_events_mut(&mut self) -> &mut Vec<LineageEventRecord> {
        &mut self.lineage_events
    }

    pub(crate) fn lineage_decision_log_mut(&mut self) -> &mut Vec<LineageDecisionRecord> {
        &mut self.lineage_decision_log
    }
}

fn vector_capacity_bytes<T>(values: &Vec<T>) -> u64 {
    (values.capacity() as u64).saturating_mul(std::mem::size_of::<T>() as u64)
}

/// Receiver-scoped fixtures for the Relational unit courts.
#[doc(hidden)]
pub trait PublishedLineageArtifactFixturePort: Sized {
    fn lineage_decision_log_mut_for_test(&mut self) -> &mut Vec<LineageDecisionRecord>;
    fn lineage_events_mut_for_test(&mut self) -> &mut Vec<LineageEventRecord>;
    fn group_lineage_mut_for_test(&mut self) -> &mut Vec<u8>;
}

impl PublishedLineageArtifactFixturePort for PublishedLineageArtifact {
    fn lineage_decision_log_mut_for_test(&mut self) -> &mut Vec<LineageDecisionRecord> {
        self.lineage_decision_log_mut()
    }

    fn lineage_events_mut_for_test(&mut self) -> &mut Vec<LineageEventRecord> {
        self.lineage_events_mut()
    }

    fn group_lineage_mut_for_test(&mut self) -> &mut Vec<u8> {
        &mut self.group_lineage
    }
}
