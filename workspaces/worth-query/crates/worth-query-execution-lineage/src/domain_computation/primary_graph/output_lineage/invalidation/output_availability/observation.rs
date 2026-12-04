//! Native comparison of a retained source slot; no scheduling or producer work.

use super::super::mark_state::MarkState;
use crate::domain_computation::primary_graph::application_attempt::fact::{
    effect_support::source_stop, image::FactReadImage, source_currentness::attempt_failure,
};
use std::fmt;
use std::sync::Arc;
use worth_execution::ExecutionRequest;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_relational::facade::mvcc::CompanionPreflightStop;

use worth_relational::facade::runtime::{
    RelationalAppliedCandidateReadIdentity, RelationalPinnedRead, RelationalRuntime,
};
use worth_relational::facade::snapshots::SnapshotHandle;

use super::super::full_verification::FullVerificationDecision;
use super::ObservedSourcePublication;
use super::OutputSourceAddress;
use super::SourceInvalidationOwner;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Stop;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;

/// Sealed owner port prevents a retained fact from owning its native index
/// recursively. Only the original invalidation owner implements or issues it.
pub trait SourcePublicationReader: Send + Sync {
    fn selection_image(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<(Option<Arc<MarkState>>, bool), CompanionPreflightStop>;

    fn compare_current_candidate(
        &self,
        candidate: &super::super::super::WorthQueryCurrentOutputCandidate,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<Option<FullVerificationDecision>, Stop>;

    fn compare(
        &self,
        observed: &ObservedSourcePublication,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        positioned: &PositionedRelationalSnapshot,
    ) -> Result<bool, Stop>;
}

pub fn bind_owner(
    owner: &Arc<SourceInvalidationOwner>,
) -> std::sync::Weak<dyn SourcePublicationReader> {
    let port: Arc<dyn SourcePublicationReader> = owner.clone();
    Arc::downgrade(&port)
}

impl fmt::Debug for ObservedSourcePublication {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output
            .debug_struct("ObservedSourcePublication")
            .field("address", &self.address)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl PartialEq for ObservedSourcePublication {
    fn eq(&self, other: &Self) -> bool {
        self.address == other.address
            && self.posture() == other.posture()
            && self.source_epoch == other.source_epoch
            && Arc::ptr_eq(&self.state, &other.state)
    }
}

impl Eq for ObservedSourcePublication {}

impl ObservedSourcePublication {
    pub fn admits_applied_absence(
        &self,
        principal: worth_relational::facade::identity::EntityId,
        scope: worth_relational::facade::identity::EntityId,
        candidate: &worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
    ) -> bool {
        self.awaiting_first
            && self.state.heads.is_empty()
            && self.read_closure.is_unpublished_applied()
            && self
                .read_closure
                .admits_applied_read(principal, scope, candidate)
    }
    pub fn applied_candidate(
        &self,
    ) -> Option<&worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity> {
        self.read_closure.applied_candidate()
    }
    pub fn applied_current_in(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        candidate: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<bool, worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>
    {
        self.read_closure
            .applied_current_in(execution, runtime, before, candidate)
    }

    pub fn applied_support_equal(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        after_own: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
        complete: &worth_relational::facade::runtime::RelationalPinnedRead<
            worth_relational::facade::runtime::RelationalAppliedCandidateReadIdentity,
        >,
    ) -> Result<bool, worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial>
    {
        self.read_closure
            .applied_support_equal(execution, runtime, before, after_own, complete)
    }
    pub fn address(&self) -> Arc<OutputSourceAddress> {
        Arc::clone(&self.address)
    }

    pub fn posture(&self) -> worth_query_execution_contracts::facade::ObservedOutputPosture {
        self.candidate.as_ref().map_or(
            worth_query_execution_contracts::facade::ObservedOutputPosture::Pending,
            |c| c.as_candidate().expected(),
        )
    }
    pub fn touches_entity(&self, entity: worth_relational::facade::identity::EntityId) -> bool {
        self.source_facts()
            .iter()
            .any(|fact| fact.touches_entity(entity))
    }

    pub fn source_epoch(&self) -> [u8; 32] {
        self.source_epoch.bytes()
    }

    pub fn completed_heads(
        &self,
    ) -> impl ExactSizeIterator<
        Item = (
            &str,
            [u8; 32],
            worth_runtime_world::facade::ProductBranchIncarnation,
            u64,
            usize,
        ),
    > {
        self.state.heads.iter().map(|head| {
            let (occurrence, generation, slot) = head.identity.address();
            (
                head.key.source.output_binding.as_str(),
                head.key.partition,
                occurrence,
                generation,
                slot,
            )
        })
    }

    pub fn posting_facts(
        &self,
    ) -> impl Iterator<Item = &crate::domain_computation::primary_graph::WorthQueryApplicationObservedFact>
    {
        self.read_closure
            .facts()
            .iter()
            .chain(self.read_closure.authorization_facts())
            .chain(
                self.candidate
                    .iter()
                    .flat_map(|candidate| candidate.as_candidate().posting_facts()),
            )
    }

    pub fn source_facts(
        &self,
    ) -> &crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload {
        self.read_closure.facts()
    }

    /// Compare only a native snapshot of this original source/branch. An
    /// evicted or unaligned slot is unavailable; absence never means Pending.
    pub fn remains_equal(
        &self,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
    ) -> Result<bool, crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure>{
        use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure as Stop;
        let positioned = runtime
            .read_truth()
            .positioned_snapshot(snapshot)
            .map_err(|_| Stop::Unavailable)?;
        if positioned.runtime_instance_id() != self.selected.runtime_instance_id()
            || positioned.branch_id() != self.selected.branch_id()
        {
            return Err(Stop::Unavailable);
        }
        if self.read_closure.is_unpublished_applied()
            && (positioned.root_id() != self.selected.root_id()
                || positioned.commit_id() != self.selected.commit_id()
                || positioned.position() != self.selected.position())
        {
            return Err(Stop::Unavailable);
        }
        self.owner.upgrade().ok_or(Stop::Unavailable)?.compare(
            self,
            runtime,
            execution,
            snapshot,
            &positioned,
        )
    }
}

impl SourcePublicationReader for SourceInvalidationOwner {
    fn selection_image(
        &self,
        at: &PositionedRelationalSnapshot,
    ) -> Result<(Option<Arc<MarkState>>, bool), CompanionPreflightStop> {
        self.selected_family_image(at)
    }

    fn compare_current_candidate(
        &self,
        candidate: &super::super::super::WorthQueryCurrentOutputCandidate,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
    ) -> Result<Option<FullVerificationDecision>, Stop> {
        candidate.compare_at(execution, runtime, snapshot, self, selected)
    }

    fn compare(
        &self,
        observed: &ObservedSourcePublication,
        runtime: &RelationalRuntime,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        snapshot: &SnapshotHandle,
        positioned: &PositionedRelationalSnapshot,
    ) -> Result<bool, Stop> {
        let cell = self
            .cell_for_read(positioned)
            .map_err(publication_admission_stop)?
            .ok_or(Stop::Unavailable)?;
        let image = cell.read_image();

        let state = if image.root_id() == positioned.root_id()
            && image.commit_id() == positioned.commit_id()
            && image.position() == positioned.position()
        {
            &image.payload().current
        } else {
            &image
                .payload()
                .past
                .get(&positioned.position())
                .filter(|past| {
                    past.root_id == positioned.root_id() && past.commit_id == positioned.commit_id()
                })
                .ok_or(Stop::Unavailable)?
                .state
        };

        let actual = state
            .source_publications
            .get(&observed.address)
            .ok_or(Stop::Unavailable)?;
        let mut equal = Arc::ptr_eq(actual, &observed.state);
        if equal {
            observed
                .read_closure
                .validate_for_publication(execution, runtime, snapshot)
                .map_err(Stop::OutputObservation)?;
            equal = observed
                .read_closure
                .source_facts_current(execution, runtime, snapshot)?;
        }
        if equal && let Some(candidate) = &observed.candidate {
            equal = candidate
                .as_candidate()
                .remains_in(execution, self, runtime, snapshot, positioned)
                .map_err(Stop::OutputObservation)?;
        }
        Ok(equal)
    }
}

impl ObservedSourcePublication {
    pub(crate) fn remains_equal_in(
        &self,
        image: &FactReadImage<'_>,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<bool, Stop> {
        let FactReadImage {
            runtime,
            before: snapshot,
            applied,
        } = *image;
        if !self.remains_equal(runtime, execution, snapshot)? {
            return Ok(false);
        }
        match applied {
            Some(pin) if self.applied_candidate().is_some() => self
                .applied_current_in(execution, runtime, snapshot, pin)
                .map_err(attempt_failure),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }

    pub(crate) fn remains_equal_in_pair(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        before: &SnapshotHandle,
        after_own: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
        complete: &RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    ) -> Result<bool, Denial> {
        Ok(self.applied_candidate().is_some()
            && self
                .remains_equal(runtime, execution, before)
                .map_err(source_stop)?
            && self.applied_support_equal(execution, runtime, before, after_own, complete)?)
    }
}

pub(crate) fn publication_admission_stop(stop: CompanionPreflightStop) -> Stop {
    match stop {
        CompanionPreflightStop::Execution(cause) => Stop::Execution(cause),
        other => Stop::OutputObservation(
            crate::domain_computation::primary_graph::invariant_projection::consumed_output::map_admission_stop(other),
        ),
    }
}
