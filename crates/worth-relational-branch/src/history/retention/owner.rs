use worth_relational_contracts::internal_port::history::retention::cost_counters::snapshot::RelationalRetentionCostCountersOwnerPort as _;
pub mod component_capture;
pub mod index_roots;
pub mod retired_roots;
pub(super) use component_capture::has_live_obligation_room;
pub use component_capture::CapturedExternalCheckpointComponents;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use crate::branch::identity::RelationalBranchIdentity;
use crate::branch::root::RelationalBranchRoot;

use super::cost_counters::{RelationalRetentionAtomicCounters, RelationalRetentionCostCounters};

const MAX_LIVE_ROOT_OBLIGATIONS: usize = 65_536;
// Exact history consumers can retain a root for each of 10k publications.
// Keep this owner inventory finite while admitting that supported history.
const MAX_RETIRED_BRANCH_ROOTS: usize = 16_384;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationalRetentionAcquisitionDenial {
    OwnerUnavailable,
    CapacityExhausted,
    IdentityExhausted,
    RootSetTooLarge,
    BindingMismatch,
}

#[derive(Debug, Clone)]
pub struct RelationalBranchRetentionOwner {
    pub(super) inner: Arc<dyn BranchRetentionOwnerBacking>,
}

// The owner, its bindings and retirement custody share the same allocation.
pub(super) trait BranchRetentionOwnerBacking: std::fmt::Debug + Send + Sync {
    fn owner(&self) -> &RelationalBranchRetentionOwnerInner;
}

impl BranchRetentionOwnerBacking for RelationalBranchRetentionOwnerInner {
    fn owner(&self) -> &RelationalBranchRetentionOwnerInner {
        self
    }
}

impl std::ops::Deref for dyn BranchRetentionOwnerBacking {
    type Target = RelationalBranchRetentionOwnerInner;

    fn deref(&self) -> &Self::Target {
        self.owner()
    }
}

#[derive(Debug)]
pub(super) struct RelationalBranchRetentionOwnerInner {
    pub(super) runtime_instance_id: u64,
    pub(super) external_cut: Mutex<()>,
    /// Serializes retired-root reclamation measurement through actual root drop
    /// so a concurrent pass never observes an already-removed-but-not-dropped
    /// root as an outside holder of shared regions or backing.
    pub(super) reclamation_gate: Mutex<()>,
    pub(super) component_capture_pause:
        std::sync::OnceLock<Mutex<Option<Arc<super::capture_pause::CapturePause>>>>,
    pub(super) reclamation_court: std::sync::OnceLock<super::reclamation_court::ReclamationCourt>,
    max_live_root_obligations: usize,
    max_retired_branch_roots: usize,
    pub(super) live_head_count: AtomicUsize,
    pub(super) live_publication_basis_count: AtomicUsize,
    live_retention_count: AtomicUsize,
    pub(super) ordinary_counters: RelationalRetentionAtomicCounters,
    pub(super) head_install_count: AtomicU64,
    pub(super) head_transfer_count: AtomicU64,
    pub(super) next_retirement_generation: AtomicU64,
    pub(super) retirement_slot_count: AtomicUsize,
    pub(super) retired_root_count: AtomicUsize,
    pub(super) retired_roots: RwLock<retired_roots::RetiredBranchRoots>,
    pub(super) retired_root_locators: super::root_locators::RetiredRootLocators,
    pub(super) retired_enqueue_count: AtomicU64,
    pub(super) index_retention_roots_examined: AtomicU64,
    pub(super) maintenance_counters: Mutex<RelationalRetentionCostCounters>,
}

#[derive(Debug)]
pub(super) struct RelationalRetiredBranchRoot {
    pub(super) root: Arc<RelationalBranchRoot>,
    pub(super) branch_bindings: std::collections::BTreeMap<
        crate::history::data::BranchId,
        super::RelationalBranchRetentionBinding,
    >,
    pub(super) historical_binding: super::RelationalBranchRetentionBinding,
    // Only recovered observations need a registry here. Weak registrations
    // share admission identity without extending the lifetime of any basis.
    pub(super) recovered_bases:
        std::sync::OnceLock<crate::branch::basis_registry::RelationalBranchBasisRegistry>,
    pub(super) reservations: worth_foundational::DagReferenceCount,
    pub(super) dirty: worth_foundational::DagDirtyLinks<usize>,
    pub(super) retired: bool,
    pub(super) generation: u64,
}

impl RelationalBranchRetentionOwner {
    pub fn checkpoint_components(
        &self,
        current: impl FnOnce() -> Vec<super::RelationalBranchRetentionBinding>,
    ) -> Vec<crate::branch::basis::AdmittedRelationalBranchBasis> {
        let _cut = self
            .inner
            .external_cut
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // A live lane can appear at several roots, and a closed branch can
        // have several recovered lanes. Visit each actual lane once.
        let mut lanes = std::collections::BTreeMap::new();
        {
            let roots = self.inner.read_retired_roots();
            for binding in roots
                .values()
                .flat_map(|entry| entry.branch_bindings.values())
            {
                lanes
                    .entry(binding.checkpoint_lane_identity())
                    .or_insert_with(|| binding.clone());
            }
        }
        self.inner.pause_component_capture();
        // Collect current lanes inside the same external acquire/release cut.
        lanes.extend(
            current()
                .into_iter()
                .map(|binding| (binding.checkpoint_lane_identity(), binding)),
        );
        lanes
            .into_values()
            .flat_map(|binding| binding.checkpoint_components())
            .collect()
    }

    /// Capacity retained outside the runtime's own live branch heads and
    /// their head-owned publication predecessor bases.
    /// These are the native admission/release counters, not diagnostic totals.
    pub fn has_detached_obligations(&self) -> bool {
        let live_heads = self.inner.live_head_count.load(Ordering::Acquire);
        let head_owned = if live_heads == 0 {
            0
        } else {
            live_heads.saturating_add(
                self.inner
                    .live_publication_basis_count
                    .load(Ordering::Acquire),
            )
        };
        self.inner.live_retention_count.load(Ordering::Acquire) != head_owned
    }

    #[doc(hidden)]
    pub fn retired_branch_binding_count_for_test(&self) -> usize {
        self.inner
            .read_retired_roots()
            .values()
            .map(|entry| entry.branch_bindings.len())
            .sum()
    }

    pub fn new(runtime_instance_id: u64) -> Self {
        Self::new_with_limits(
            runtime_instance_id,
            MAX_LIVE_ROOT_OBLIGATIONS,
            MAX_RETIRED_BRANCH_ROOTS,
        )
    }

    fn new_with_limits(
        runtime_instance_id: u64,
        max_live_root_obligations: usize,
        max_retired_branch_roots: usize,
    ) -> Self {
        Self {
            inner: Arc::new(RelationalBranchRetentionOwnerInner {
                runtime_instance_id,
                external_cut: Mutex::new(()),
                reclamation_gate: Mutex::new(()),
                component_capture_pause: std::sync::OnceLock::new(),
                reclamation_court: std::sync::OnceLock::new(),
                max_live_root_obligations,
                max_retired_branch_roots,
                live_head_count: AtomicUsize::new(0),
                live_publication_basis_count: AtomicUsize::new(0),
                live_retention_count: AtomicUsize::new(0),
                ordinary_counters: RelationalRetentionAtomicCounters::default(),
                head_install_count: AtomicU64::new(0),
                head_transfer_count: AtomicU64::new(0),
                next_retirement_generation: AtomicU64::new(0),
                retirement_slot_count: AtomicUsize::new(0),
                retired_root_count: AtomicUsize::new(0),
                retired_roots: RwLock::default(),
                retired_root_locators: Default::default(),
                retired_enqueue_count: AtomicU64::new(0),
                index_retention_roots_examined: AtomicU64::new(0),
                maintenance_counters: Mutex::new(RelationalRetentionCostCounters::default()),
            }),
        }
    }

    pub fn with_test_limits(
        runtime_instance_id: u64,
        max_live_root_obligations: usize,
        max_retired_branch_roots: usize,
    ) -> Self {
        Self::new_with_limits(
            runtime_instance_id,
            max_live_root_obligations,
            max_retired_branch_roots,
        )
    }

    pub fn binding(&self) -> super::RelationalBranchRetentionBinding {
        super::RelationalBranchRetentionBinding::new(&self.inner, None)
    }

    pub fn install_head(
        &self,
        identity: RelationalBranchIdentity,
        root: &Arc<RelationalBranchRoot>,
    ) -> Result<super::RelationalHeadRetentionObligation, RelationalRetentionAcquisitionDenial>
    {
        if identity.runtime_instance_id() != self.inner.runtime_instance_id {
            return Err(RelationalRetentionAcquisitionDenial::OwnerUnavailable);
        }
        reserve_live_retention_capacity(&self.inner)?;
        self.inner.live_head_count.fetch_add(1, Ordering::Relaxed);
        self.inner
            .head_install_count
            .fetch_add(1, Ordering::Relaxed);
        Ok(super::RelationalHeadRetentionObligation::new(
            &self.inner,
            identity,
            Arc::clone(root),
        ))
    }

    pub fn retired_root_count(&self) -> usize {
        self.inner.retired_root_count.load(Ordering::Acquire)
    }

    pub fn counters(&self) -> RelationalRetentionCostCounters {
        let mut counters = lock_maintenance_counters(&self.inner)
            .to_owned()
            .saturating_add(self.inner.ordinary_counters.snapshot());
        counters.head_installs = self.inner.head_install_count.load(Ordering::Relaxed);
        counters.head_transfers = self.inner.head_transfer_count.load(Ordering::Relaxed);
        counters.retired_root_enqueues = self.inner.retired_enqueue_count.load(Ordering::Relaxed);
        counters.index_retention_roots_examined = self
            .inner
            .index_retention_roots_examined
            .load(Ordering::Relaxed);
        counters
    }

    pub fn acquire_retired_observation(
        &self,
        commit_id: crate::history::data::CommitId,
    ) -> Result<
        Option<(Arc<RelationalBranchRoot>, super::RelationalRetentionGuard)>,
        RelationalRetentionAcquisitionDenial,
    > {
        let Some((root, binding)) = self
            .inner
            .retired_root_locators
            .snapshot(commit_id)
            .into_iter()
            .find_map(|(root_key, generation)| {
                self.inner
                    .read_retired_roots()
                    .get(&root_key)
                    .filter(|retired| retired.generation == generation)
                    .map(|retired| {
                        (
                            Arc::clone(&retired.root),
                            retired.historical_binding.clone(),
                        )
                    })
            })
        else {
            return Ok(None);
        };
        let guard = binding.acquire(
            super::RelationalRetentionObligationKind::Observation,
            vec![Arc::clone(&root)],
            None,
        )?;
        Ok(Some((root, guard)))
    }
}

pub(super) fn lock_maintenance_counters(
    owner: &RelationalBranchRetentionOwnerInner,
) -> std::sync::MutexGuard<'_, RelationalRetentionCostCounters> {
    owner
        .maintenance_counters
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(super) fn reserve_live_obligation_capacity(
    owner: &RelationalBranchRetentionOwnerInner,
) -> Result<(), RelationalRetentionAcquisitionDenial> {
    reserve_live_retention_capacity(owner)
}

pub(super) fn release_live_obligation_capacity(owner: &RelationalBranchRetentionOwnerInner) {
    owner.live_retention_count.fetch_sub(1, Ordering::Release);
}

pub(super) fn has_live_obligation_capacity(owner: &RelationalBranchRetentionOwnerInner) -> bool {
    owner.live_retention_count.load(Ordering::Acquire) != 0
}

pub(super) fn release_live_head_capacity(owner: &RelationalBranchRetentionOwnerInner) {
    owner.live_head_count.fetch_sub(1, Ordering::Relaxed);
    owner.live_retention_count.fetch_sub(1, Ordering::Release);
}

fn reserve_live_retention_capacity(
    owner: &RelationalBranchRetentionOwnerInner,
) -> Result<(), RelationalRetentionAcquisitionDenial> {
    let mut current = owner.live_retention_count.load(Ordering::Acquire);
    loop {
        if current >= owner.max_live_root_obligations {
            return Err(RelationalRetentionAcquisitionDenial::CapacityExhausted);
        }
        match owner.live_retention_count.compare_exchange_weak(
            current,
            current + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return Ok(()),
            Err(observed) => current = observed,
        }
    }
}

pub(super) fn reserve_live_head_capacity(
    owner: &RelationalBranchRetentionOwnerInner,
) -> Result<(), RelationalRetentionAcquisitionDenial> {
    reserve_live_retention_capacity(owner)
}

pub(super) fn reserve_retirement_slot(
    owner: &RelationalBranchRetentionOwnerInner,
) -> Result<u64, RelationalRetentionAcquisitionDenial> {
    let mut current = owner.retirement_slot_count.load(Ordering::Acquire);
    loop {
        if current >= owner.max_retired_branch_roots {
            return Err(RelationalRetentionAcquisitionDenial::CapacityExhausted);
        }
        match owner.retirement_slot_count.compare_exchange_weak(
            current,
            current + 1,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(observed) => current = observed,
        }
    }
    let retirement_generation = {
        let update_counter = &owner.next_retirement_generation;
        let mut generation = update_counter.load(Ordering::Acquire);
        loop {
            let Some(updated_value) = generation.checked_add(1) else {
                break Err(generation);
            };
            match update_counter.compare_exchange_weak(
                generation,
                updated_value,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(previous) => break Ok(previous),
                Err(reloaded_value) => generation = reloaded_value,
            }
        }
    };
    match retirement_generation {
        Ok(previous) => Ok(previous + 1),
        Err(_) => {
            release_retirement_slot(owner);
            Err(RelationalRetentionAcquisitionDenial::IdentityExhausted)
        }
    }
}

pub(super) fn release_retirement_slot(owner: &RelationalBranchRetentionOwnerInner) {
    owner.retirement_slot_count.fetch_sub(1, Ordering::Release);
}
