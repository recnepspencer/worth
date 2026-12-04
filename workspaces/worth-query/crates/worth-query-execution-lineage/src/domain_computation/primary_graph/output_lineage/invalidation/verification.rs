//! Source verification grants only a same-image dirty-mark edit. It does not
//! prove canonical output equality or authorize downstream cutoff.

use std::sync::Arc;

use worth_relational::facade::mvcc::CompanionBranchCell;
use worth_relational::facade::mvcc::CompanionBranchImage;
use worth_relational::facade::mvcc::CompanionCellEditStop;
use worth_relational::facade::mvcc::CompanionPreflightStop;
use worth_relational::facade::runtime::PositionedRelationalSnapshot;
use worth_relational::facade::runtime::RelationalRuntime;
use worth_relational::facade::snapshots::SnapshotHandle;

use crate::domain_computation::primary_graph::application_attempt::Movement;
use crate::domain_computation::primary_graph::application_attempt::WorthQuerySourceCurrentnessFailure;

use super::super::RecordedSettlementIdentity;
use super::mark_state::SettlementCurrentness;
use super::mark_state::SettlementMarks;
use super::source_alignment::BranchMarkRoot;
use super::source_alignment::SnapshotAlignedMarkState;
use super::SourceInvalidationOwner;

#[derive(Debug)]
pub enum SettlementVerificationStop {
    Alignment,
    Admission(CompanionPreflightStop),
    SourceRead(WorthQuerySourceCurrentnessFailure),
    Edit(CompanionCellEditStop),
    PendingUpstream,
}

impl From<CompanionPreflightStop> for SettlementVerificationStop {
    fn from(value: CompanionPreflightStop) -> Self {
        Self::Admission(value)
    }
}

impl From<worth_query_execution_contracts::facade::SettlementRegistrationStop>
    for SettlementVerificationStop
{
    fn from(stop: worth_query_execution_contracts::facade::SettlementRegistrationStop) -> Self {
        match stop {
            worth_query_execution_contracts::facade::SettlementRegistrationStop::Alignment(_)
            | worth_query_execution_contracts::facade::SettlementRegistrationStop::Foreign
            | worth_query_execution_contracts::facade::SettlementRegistrationStop::SourceUnavailable => Self::Alignment,
            worth_query_execution_contracts::facade::SettlementRegistrationStop::Admission(reason) => Self::Admission(reason),
            worth_query_execution_contracts::facade::SettlementRegistrationStop::Edit(reason) => Self::Edit(reason),
        }
    }
}

pub enum DirtyReverification {
    Verified(VerifiedDirtySettlement),
    HistoricalCurrent,
    AlreadyCurrent,
    ChangedOrdinal(usize),
    ChangedComputation,
}

/// Minted only after native comparisons at the exact selected source root.
/// The non-clone image binds cell topology, source position, and derived row.
pub struct VerifiedDirtySettlement {
    runtime_instance_id: u64,
    cell: CompanionBranchCell<BranchMarkRoot>,
    image: CompanionBranchImage<BranchMarkRoot>,
    identity: Arc<RecordedSettlementIdentity>,
    row: Arc<SettlementMarks>,
}

impl SourceInvalidationOwner {
    pub fn reverify_dirty(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        runtime: &RelationalRuntime,
        snapshot: &SnapshotHandle,
        selected: &PositionedRelationalSnapshot,
        identity: &Arc<RecordedSettlementIdentity>,
    ) -> Result<DirtyReverification, SettlementVerificationStop> {
        // Resolving the native root precedes reading its mark image. The
        // positioned proof is descriptive; this pins its actual read source.

        let actual = runtime
            .read_truth()
            .positioned_snapshot(snapshot)
            .map_err(|_| SettlementVerificationStop::Alignment)?;
        if &actual != selected || selected.runtime_instance_id() != self.runtime_instance_id {
            return Err(SettlementVerificationStop::Alignment);
        }
        let cell = self
            .cell_for_read(selected)?
            .ok_or(SettlementVerificationStop::Alignment)?;
        let image = cell.read_image();

        let aligned = SnapshotAlignedMarkState::observe_image(&image, selected)
            .map_err(|_| SettlementVerificationStop::Alignment)?;

        let live = image.root_id() == selected.root_id()
            && image.commit_id() == selected.commit_id()
            && image.position() == selected.position();
        let state = if live {
            &image.payload().current
        } else {
            &image
                .payload()
                .past
                .get(&selected.position())
                .expect("aligned historical image retains its selected state")
                .state
        };

        let row = Arc::clone(
            state
                .settlements
                .get(identity)
                .ok_or(SettlementVerificationStop::Alignment)?,
        );
        if row.facts.for_comparison().is_none() {
            return Ok(DirtyReverification::ChangedComputation);
        }
        let ordinals = match aligned.currentness(identity) {
            SettlementCurrentness::Clean => return Ok(DirtyReverification::AlreadyCurrent),
            SettlementCurrentness::Dirty(ordinals) => ordinals.clone(),
            SettlementCurrentness::PendingUpstream(_) => {
                return Err(SettlementVerificationStop::PendingUpstream)
            }
            SettlementCurrentness::FullVerificationRequired(_) | SettlementCurrentness::Foreign => {
                return Err(SettlementVerificationStop::Alignment)
            }
        };
        for ordinal in ordinals {
            let fact = row
                .fact_at(ordinal)
                .ok_or(SettlementVerificationStop::Alignment)?;
            let movement = fact
                .source_currentness_in(runtime, execution, snapshot)?
                .map_err(SettlementVerificationStop::SourceRead)?;
            if movement.movement() == Movement::Moved {
                return Ok(DirtyReverification::ChangedOrdinal(ordinal));
            }
        }
        if !live {
            return Ok(DirtyReverification::HistoricalCurrent);
        }
        Ok(DirtyReverification::Verified(VerifiedDirtySettlement {
            runtime_instance_id: self.runtime_instance_id,
            cell,
            image,
            identity: Arc::clone(identity),
            row,
        }))
    }

    /// Historical states remain immutable. A concurrent native delivery or
    /// registration invalidates the sealed image and leaves dirty marks intact.
    pub fn clear_verified_dirty(
        &self,
        verified: VerifiedDirtySettlement,
    ) -> Result<(), SettlementVerificationStop> {
        let VerifiedDirtySettlement {
            runtime_instance_id,
            cell,
            image,
            identity,
            row,
        } = verified;
        if runtime_instance_id != self.runtime_instance_id {
            return Err(SettlementVerificationStop::Alignment);
        }

        let mut replacement = (*row).clone();
        replacement.dirty_ordinals = im::OrdSet::new();
        let mut state = (*image.payload().current).clone();
        state.dirty_ordinal_count -= row.dirty_ordinals.len();

        state.settlements.insert(identity, Arc::new(replacement));
        let root = {
            let mut root = (**image.payload()).clone();
            root.current = Arc::new(state);
            root
        };
        let prepared = self
            .prepare_root_replacement(cell, image, Arc::new(root))
            .map_err(SettlementVerificationStop::from)?;
        let cleanup = prepared
            .install()
            .map_err(|stopped| SettlementVerificationStop::Edit(stopped.reason()))?;
        drop(cleanup);
        Ok(())
    }
}

mod court_doors_for_test;

impl From<SettlementVerificationStop>
    for worth_query_execution_contracts::facade::ConsumedOutputVerificationStop
{
    fn from(stop: SettlementVerificationStop) -> Self {
        match stop {
            SettlementVerificationStop::SourceRead(
                WorthQuerySourceCurrentnessFailure::ManagedIndex(cause),
            ) => Self::ManagedIndex(cause),
            SettlementVerificationStop::SourceRead(
                WorthQuerySourceCurrentnessFailure::OutputObservation(stop),
            ) => stop,
            SettlementVerificationStop::SourceRead(
                WorthQuerySourceCurrentnessFailure::Execution(cause),
            ) => Self::Execution(cause),
            SettlementVerificationStop::Admission(stop) => Self::from(stop),
            SettlementVerificationStop::SourceRead(
                WorthQuerySourceCurrentnessFailure::WorkBudgetExceeded,
            ) => Self::WorkExhausted,
            SettlementVerificationStop::SourceRead(
                WorthQuerySourceCurrentnessFailure::Unavailable,
            )
            | SettlementVerificationStop::Alignment => Self::Unavailable,
            SettlementVerificationStop::PendingUpstream => Self::PendingUpstream,
            SettlementVerificationStop::Edit(stop) => Self::RetryCurrentness(stop),
        }
    }
}
