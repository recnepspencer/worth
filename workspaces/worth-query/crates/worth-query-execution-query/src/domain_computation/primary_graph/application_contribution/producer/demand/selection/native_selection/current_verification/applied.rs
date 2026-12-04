//! Existing outputs verified at this exact proposed edit, never Current or settlement.
use super::*;
use crate::domain_computation::primary_graph::application_attempt::retained_decision_facts::StorageControl;
use crate::domain_computation::primary_graph::application_attempt::fact::payload::{FactPayload, FactSequence};
use crate::domain_computation::primary_graph::application_contribution::producer::execution::denial::candidate_support_denied;

use crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact as Fact;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as AttemptDenial;

use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_relational::facade::{
    identity::EntityId,
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime},
    snapshots::SnapshotHandle,
};
mod custody;
mod expectations;
mod qualification;
type Pin = RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>;
pub struct VerifiedAppliedParent {
    publication: Option<worth_relational::facade::mvcc::RelationalRequiredOutputPublication>,
    source: EntityId,
    partition: [u8; 32],
    family: &'static str,
    pin: Pin,
    facts: FactPayload,
    read: Option<crate::domain_computation::primary_graph::provider::ParentRead>,
}
impl VerifiedAppliedParent {
    /// The retention a coupled assembly read this parent as, once retained.
    pub fn read(&self) -> Option<crate::domain_computation::primary_graph::provider::ParentRead> {
        self.read
    }
    pub fn retained_as(
        &mut self,
        read: crate::domain_computation::primary_graph::provider::ParentRead,
    ) {
        self.read = Some(read);
    }
    pub fn publication(
        &self,
    ) -> Option<&worth_relational::facade::mvcc::RelationalRequiredOutputPublication> {
        self.publication.as_ref()
    }
    pub fn source(&self) -> EntityId {
        self.source
    }
    pub fn family(&self) -> &'static str {
        self.family
    }
    /// Whether `route` is this output's route: the family, scope root and
    /// source partition this parent was verified against, published or not.
    pub fn has_route(
        &self,
        route: &worth_relational::facade::mvcc::RequiredOutputPublicationMeaning,
    ) -> bool {
        route.family == self.family
            && route.source_scope == self.source
            && route.source_partition.bytes() == &self.partition
    }
    pub fn pin(&self) -> &Pin {
        &self.pin
    }
    /// The verification's retained proofs.
    pub fn facts(&self) -> impl Iterator<Item = &Fact> {
        self.facts.iter()
    }
    pub fn changed_fact(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        earlier: &Pin,
        image: &Pin,
    ) -> Result<Option<&Fact>, AttemptDenial> {
        for fact in self.facts.iter() {
            if !fact.support_equal_after_own_effect(execution, runtime, before, earlier, image)? {
                return Ok(Some(fact));
            }
        }
        Ok(None)
    }
}

mod coordination;
