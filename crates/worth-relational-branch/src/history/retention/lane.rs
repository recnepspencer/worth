use worth_relational_contracts::internal_port::runtime::interruption_counters::RelationalInterruptionCostCountersOwnerPort as _;
pub mod acquisition;
pub mod gate_trial;
pub use acquisition::RelationalRetentionRequestAcquisitionDenial;
pub use gate_trial::{RelationalRetentionCensusForTest, RelationalRetentionGateForTest};
pub mod record;
pub mod root_counts;
pub mod roots;
use record::RelationalRetentionObligationRecord;
use root_counts::release_root;
use roots::{RetainedRoots, RootIds};
use worth_execution::{ExecutionOrderedMap, ExecutionOrderedMapCell};
pub mod retained_release;
pub mod retirement;
#[cfg(test)]
pub(crate) use retained_release::assert_external_cut_and_lane_busy;
pub use retained_release::assert_recovered_cut_and_lane_busy_for_test;
pub use retained_release::{
    RelationalRetentionRetirementCustody, RelationalRetentionRetirementError,
};

use std::sync::{Arc, Mutex, Weak};

use crate::branch::identity::RelationalBranchIdentity;
use crate::branch::root::RelationalBranchRoot;

use super::cost_counters::{record_acquire, record_release};
use super::owner::{
    release_live_obligation_capacity, reserve_live_obligation_capacity,
    BranchRetentionOwnerBacking, RelationalBranchRetentionOwnerInner,
};
use super::{
    RelationalRetentionAcquisitionDenial, RelationalRetentionCostCounters,
    RelationalRetentionObligationKind,
};

#[derive(Debug, Clone)]
pub struct RelationalBranchRetentionBinding {
    pub(super) owner: Weak<dyn BranchRetentionOwnerBacking>,
    lane: Arc<dyn BranchRetentionLaneBacking>,
}

trait BranchRetentionLaneBacking: std::fmt::Debug + Send + Sync {
    fn lane(&self) -> &RelationalBranchRetentionLane;
}

impl BranchRetentionLaneBacking for RelationalBranchRetentionLane {
    fn lane(&self) -> &RelationalBranchRetentionLane {
        self
    }
}

impl std::ops::Deref for dyn BranchRetentionLaneBacking {
    type Target = RelationalBranchRetentionLane;

    fn deref(&self) -> &Self::Target {
        self.lane()
    }
}

#[derive(Debug)]
struct RelationalBranchRetentionLane {
    identity: Option<RelationalBranchIdentity>,
    state: Mutex<RelationalBranchRetentionLaneState>,
}

#[derive(Debug, Default)]
struct RelationalBranchRetentionLaneState {
    next_obligation_id: u64,
    obligations: ExecutionOrderedMap<u64, RelationalRetentionObligationRecord>,
    root_obligations: ExecutionOrderedMap<u64, usize>,
    active_operations: u64,
    counters: RelationalRetentionCostCounters,
    interruption_counters:
        crate::runtime::interruption_counters::RelationalInterruptionCostCounters,
}

#[derive(Debug)]
pub struct RelationalRetentionGuard {
    pub(super) owner: Weak<dyn BranchRetentionOwnerBacking>,
    lane: Arc<dyn BranchRetentionLaneBacking>,
    owner_identity: usize,
    obligation_id: u64,
    roots: RetainedRoots,
    terminal: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationalRetentionOwnerRelationship {
    SameOwner,
    OwnerUnavailable,
    DifferentOwner,
}

impl RelationalBranchRetentionBinding {
    pub fn same_owner(&self, other: &Self) -> bool {
        self.owner.ptr_eq(&other.owner)
    }

    pub fn has_root_obligation(&self, root_id: u64) -> bool {
        lock_lane(&self.lane)
            .root_obligations
            .contains_key(&root_id)
    }

    pub(super) fn try_has_root_obligation(&self, root_id: u64) -> Option<bool> {
        let state = match self.lane.state.try_lock() {
            Ok(state) => state,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        Some(state.root_obligations.contains_key(&root_id))
    }

    pub(super) fn new(
        owner: &Arc<dyn BranchRetentionOwnerBacking>,
        identity: Option<RelationalBranchIdentity>,
    ) -> Self {
        Self {
            owner: Arc::downgrade(owner),
            lane: Arc::new(RelationalBranchRetentionLane {
                identity,
                state: Mutex::new(RelationalBranchRetentionLaneState::default()),
            }),
        }
    }

    pub fn install_head(
        &self,
        identity: RelationalBranchIdentity,
        root: &Arc<RelationalBranchRoot>,
    ) -> Result<super::RelationalHeadRetentionObligation, RelationalRetentionAcquisitionDenial>
    {
        let owner = self
            .owner
            .upgrade()
            .ok_or(RelationalRetentionAcquisitionDenial::OwnerUnavailable)?;
        if identity.runtime_instance_id() != owner.runtime_instance_id {
            return Err(RelationalRetentionAcquisitionDenial::OwnerUnavailable);
        }
        super::owner::reserve_live_head_capacity(&owner)?;
        owner
            .live_head_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        owner
            .head_install_count
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(super::RelationalHeadRetentionObligation::new(
            &owner,
            identity,
            Arc::clone(root),
        ))
    }

    pub fn active_operation_count(
        &self,
        identity: &RelationalBranchIdentity,
    ) -> Result<u64, RelationalRetentionAcquisitionDenial> {
        self.owner
            .upgrade()
            .ok_or(RelationalRetentionAcquisitionDenial::OwnerUnavailable)?;
        if self.lane.identity.as_ref() != Some(identity) {
            return Err(RelationalRetentionAcquisitionDenial::OwnerUnavailable);
        }
        Ok(lock_lane(&self.lane).active_operations)
    }

    pub fn counters(&self) -> RelationalRetentionCostCounters {
        lock_lane(&self.lane).counters
    }

    pub fn interruption_counters(
        &self,
    ) -> crate::runtime::interruption_counters::RelationalInterruptionCostCounters {
        lock_lane(&self.lane).interruption_counters
    }

    pub fn record_interruption(
        &self,
        event: crate::runtime::operation_control::interruption_event::RelationalInterruptionEvent,
    ) {
        lock_lane(&self.lane).interruption_counters.record(event);
    }

    pub fn record_head_install(&self) {
        let mut state = lock_lane(&self.lane);
        state.counters.head_installs = state.counters.head_installs.saturating_add(1);
    }

    pub fn record_head_transfer(&self) {
        let mut state = lock_lane(&self.lane);
        state.counters.head_transfers = state.counters.head_transfers.saturating_add(1);
    }

    pub fn record_retired_root_enqueue(&self) {
        let mut state = lock_lane(&self.lane);
        state.counters.retired_root_enqueues =
            state.counters.retired_root_enqueues.saturating_add(1);
    }
}

impl RelationalRetentionGuard {
    pub fn record_interruption(
        &self,
        event: crate::runtime::operation_control::interruption_event::RelationalInterruptionEvent,
    ) {
        lock_lane(&self.lane).interruption_counters.record(event);
    }
    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    pub fn owner_relationship(
        &self,
        binding: &RelationalBranchRetentionBinding,
    ) -> RelationalRetentionOwnerRelationship {
        let Some(owner) = self.owner.upgrade() else {
            return RelationalRetentionOwnerRelationship::OwnerUnavailable;
        };
        let Some(binding_owner) = binding.owner.upgrade() else {
            return RelationalRetentionOwnerRelationship::OwnerUnavailable;
        };
        if Arc::ptr_eq(&owner, &binding_owner)
            && Arc::as_ptr(&owner).cast::<()>() as usize == self.owner_identity
        {
            RelationalRetentionOwnerRelationship::SameOwner
        } else {
            RelationalRetentionOwnerRelationship::DifferentOwner
        }
    }

    pub fn release_explicitly(&mut self) -> super::RelationalBranchRetentionTerminalOutcome {
        self.release()
    }

    pub(super) fn transfer_to_performed_settlement(
        &mut self,
        current_root: Arc<RelationalBranchRoot>,
        owner: &Arc<dyn BranchRetentionOwnerBacking>,
    ) {
        let mut state = lock_lane(&self.lane);
        let RelationalBranchRetentionLaneState {
            obligations,
            root_obligations,
            ..
        } = &mut *state;
        let record = obligations
            .get(&self.obligation_id)
            .expect(/* Proof: The private live candidate token owns this registered obligation until consuming transfer or Drop; no other token can remove its ID. */ "live candidate obligation remains registered through transfer");
        // Proof: only RelationalCandidateRetentionObligation::into_performed_settlement calls this method. Its private acquire hardcodes Candidate; into_performed_settlement consumes that non-Clone token, so it cannot transfer twice.
        assert_eq!(
            /* Proof: RelationalRetentionGuard is non-Clone and owns one private obligation id. acquire inserts the exact root ids; consuming transfer updates the record and held roots together. release removes that id once under the lane Mutex and terminal prevents a second release. */
            record.kind(),
            RelationalRetentionObligationKind::Candidate
        );
        let original_ids = record.root_ids();
        let mut removed_counts: [Option<ExecutionOrderedMapCell<u64, usize>>; 2] = [None, None];
        let retained_position = original_ids.iter().position(|id| *id == current_root.id()).expect(/* Proof: Candidate acquisition holds the prepared root which consuming publication installs as the current root before settlement transfer. */ "performed root is held by the candidate");
        for (position, root) in original_ids.iter().enumerate() {
            if position != retained_position {
                removed_counts[position] = release_root(root_obligations, *root);
            }
        }
        record.transfer_settlement(current_root.id());
        record_release(
            &mut state.counters,
            RelationalRetentionObligationKind::Candidate,
        );
        owner
            .ordinary_counters
            .record_release(RelationalRetentionObligationKind::Candidate);
        record_acquire(
            &mut state.counters,
            RelationalRetentionObligationKind::PerformedSettlement,
        );
        owner
            .ordinary_counters
            .record_acquire(RelationalRetentionObligationKind::PerformedSettlement);
        drop(state);
        drop(removed_counts);
        self.roots.clear();
        self.roots.push(current_root);
    }

    fn release(&mut self) -> super::RelationalBranchRetentionTerminalOutcome {
        if self.terminal {
            return super::RelationalBranchRetentionTerminalOutcome::Released;
        }
        self.terminal = true;
        let Some(owner) = self.owner.upgrade() else {
            self.roots.clear();
            return super::RelationalBranchRetentionTerminalOutcome::OwnerUnavailable;
        };
        let mut state = lock_lane(&self.lane);
        let retired = state.release_obligation(self.obligation_id, &self.roots, &owner);
        drop(state);
        drop(retired);
        drop(std::mem::take(&mut self.roots));
        super::RelationalBranchRetentionTerminalOutcome::Released
    }
}

impl Drop for RelationalRetentionGuard {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

fn lock_lane(
    lane: &RelationalBranchRetentionLane,
) -> std::sync::MutexGuard<'_, RelationalBranchRetentionLaneState> {
    lane.state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl RelationalBranchRetentionBinding {
    pub(in crate::internal_port::history::retention) fn same_lane(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.owner, &other.owner) && Arc::ptr_eq(&self.lane, &other.lane)
    }
}
