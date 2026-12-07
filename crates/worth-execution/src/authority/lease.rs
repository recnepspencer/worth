use std::{
    num::NonZeroUsize,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed},
        Arc, Mutex,
    },
};

use rayon::ThreadPool;
use worth_foundational::{
    DeterminismContract, EquivalenceContractId, ExecutionPosture, ExecutionRequestPolicy,
};

use super::{
    equivalence::EquivalenceRegistry, CancellationToken, EquivalencePredicate,
    ExecutionMemoryReservation, MemoryLimitDenial,
};

mod array_backing;
mod byte_backing;
mod charged_lineage;
mod diagnostic;
mod fixed_backing;

#[cfg(test)]
mod idle_backing_tests;

mod interruption_view;
mod limits;
mod memory;
mod process_authority;
mod refusal;
mod reservation;
mod retained;
mod room;
mod serial_authority;
mod serial_backing;
mod stage_origin;
mod work_ledger;
mod worker_context;
mod worker_width;

pub use array_backing::{
    ExecutionArray, ExecutionArrayBuilder, ExecutionArrayIntoIter, ExecutionRequestArrayBuilder,
    ExecutionRequestArrayDenial,
};
pub use byte_backing::{ExecutionByteBuffer, ExecutionImmutableBytes};
use charged_lineage::ChargedLineage;
pub use fixed_backing::{
    ExecutionAllocationDenial, ExecutionAllocationDenialClass, ExecutionAllocationPolicy,
    ExecutionPhysicalAllocationDenialKind,
};
pub(crate) use interruption_view::{
    interruption_backing_lease, unrelated as unrelated_interruption_context,
    InterruptionViewBuilder,
};
pub use interruption_view::{ExecutionInterruptionView, ExecutionInterruptionViewDenial};
pub(in crate::authority) use memory::LeaseMemory;
use reservation::{ClaimSlot, RunInline};
pub(crate) use reservation::{ResourceReservation, SlotRefusal};
pub(crate) use stage_origin::StageOrigin;
pub use work_ledger::{
    staged_work_identity, ReadWork, ReadWorkKind, WorkLedgerEvent, WorkLedgerSink,
    WorkLedgerSnapshot,
};
pub(in crate::authority) use worker_context::active_worker_serial_memory;
use worker_context::ACTIVE_WORKER;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionAuthorityConfig {
    pub max_workers: NonZeroUsize,
    /// Optional process-wide payload-backing ceiling; finite request and ancestor ceilings also apply.
    pub charged_memory_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructionDenial {
    AlreadyConstructed,
    PoolConstruction(String),
    DuplicateEquivalenceContract(EquivalenceContractId),
    DuplicateEquivalenceIdentity([u8; 32]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseDenial {
    WorkerLimitExceedsParent,
    MemoryLimitExceedsParent,
    WorkLimitExceedsParent,
    /// A memory limit on the process or the lease's lineage refused the bytes.
    MemoryExhausted(MemoryLimitDenial),
    /// The bytes a reservation would charge do not fit the charge counter.
    ChargedBytesOverflow,
    UnrelatedNestedLease,
    /// A lease-free reservation was requested outside an active serial scope.
    NoActiveExecutionScope,
    EquivalenceContractUnavailable,
}

/// Why an authority can never lease a policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionPolicyDenial {
    WorkersExceedAuthority,
    MemoryExceedsAuthority,
    ContractUnavailable,
}

impl From<ExecutionPolicyDenial> for LeaseDenial {
    fn from(denial: ExecutionPolicyDenial) -> Self {
        match denial {
            ExecutionPolicyDenial::WorkersExceedAuthority => Self::WorkerLimitExceedsParent,
            ExecutionPolicyDenial::MemoryExceedsAuthority => Self::MemoryLimitExceedsParent,
            ExecutionPolicyDenial::ContractUnavailable => Self::EquivalenceContractUnavailable,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LeaseRequest {
    pub policy: ExecutionRequestPolicy,
    pub deadline: Option<crate::MonotonicDeadline>,
    pub cancellation: CancellationToken,
}

#[derive(Debug)]
pub struct ExecutionAuthority {
    inner: Arc<AuthorityInner>,
}

#[derive(Debug)]
struct AuthorityInner {
    config: ExecutionAuthorityConfig,
    pool: Option<Arc<ThreadPool>>,
    equivalences: EquivalenceRegistry,
    ledger: Mutex<Ledger>,
}

#[derive(Debug, Default)]
struct Ledger {
    next_id: u64,
    active_workers: usize,
    charged_memory_bytes: u64,
    /// Nodes with workers or memory charged on them. Usage itself lives on
    /// each [`LeaseNode`], so an idle ledger owns no per-node backing.
    live_nodes: usize,
    serial_budgets: std::collections::BTreeMap<u64, super::SerialMemoryBudget>,
}

impl Ledger {
    /// Workers and bytes charged on `node`. Reading through the ledger keeps
    /// every observation under the one ledger lock.
    fn usage(&self, node: &LeaseNode) -> (usize, u64) {
        node.usage.load()
    }

    /// Replaces what is charged on `node`. A node is live while anything is
    /// charged on it; becoming idle retires any serial budget attached to it.
    fn set_usage(&mut self, node: &LeaseNode, workers: usize, bytes: u64) {
        let was_live = node.usage.load() != (0, 0);
        node.usage.store(workers, bytes);
        match (was_live, (workers, bytes) != (0, 0)) {
            (false, true) => self.live_nodes += 1,
            (true, false) => {
                self.live_nodes -= 1;
                self.serial_budgets.remove(&node.id);
                debug_assert!(self.live_nodes != 0 || self.serial_budgets.is_empty());
            }
            _ => {}
        }
    }

    fn charge(&mut self, node: &LeaseNode, workers: usize, bytes: u64) {
        let (used_workers, used_bytes) = self.usage(node);
        self.set_usage(node, used_workers + workers, used_bytes + bytes);
    }

    fn release(&mut self, node: &LeaseNode, workers: usize, bytes: u64) {
        let (used_workers, used_bytes) = self.usage(node);
        self.set_usage(node, used_workers - workers, used_bytes - bytes);
    }
}

/// What is charged on one lease node. Only its authority's [`Ledger`]
/// touches it, with the ledger lock held, so that lock orders every access
/// and relaxed atomics only lend the shared node mutability.
#[derive(Debug, Default)]
struct NodeUsage {
    active_workers: AtomicUsize,
    charged_memory_bytes: AtomicU64,
}

impl NodeUsage {
    fn load(&self) -> (usize, u64) {
        (
            self.active_workers.load(Relaxed),
            self.charged_memory_bytes.load(Relaxed),
        )
    }

    fn store(&self, workers: usize, bytes: u64) {
        self.active_workers.store(workers, Relaxed);
        self.charged_memory_bytes.store(bytes, Relaxed);
    }
}

#[derive(Debug)]
pub(crate) struct LeaseNode {
    accounted: bool,
    id: u64,
    parent: Option<Arc<LeaseNode>>,
    max_workers: usize,
    posture: ExecutionPosture,
    charged_memory_bytes: Option<u64>,
    serial_budget: Option<super::SerialMemoryBudget>,
    deadline: Option<crate::MonotonicDeadline>,
    cancellation: CancellationToken,
    work_ledger: Option<Arc<WorkLedgerSink>>,
    /// Charged under the authority's ledger lock, never through a lookup table.
    usage: NodeUsage,
}

#[derive(Debug)]
pub struct ExecutionResourceLease<'a> {
    authority: Arc<AuthorityInner>,
    _authority: std::marker::PhantomData<&'a ExecutionAuthority>,
    node: Arc<LeaseNode>,
    policy: ExecutionRequestPolicy,
}

/// Cloneable read-only cancellation/deadline lineage for long domain scans.
/// It grants no workers, memory, or independent work allowance.
#[derive(Debug, Clone)]
pub struct ExecutionLeaseStatus {
    node: Arc<LeaseNode>,
}

impl<'a> ExecutionResourceLease<'a> {
    pub(crate) fn equivalence_predicate(&self) -> Option<&EquivalencePredicate> {
        match self.policy.determinism() {
            DeterminismContract::CanonicalBitwise => None,
            DeterminismContract::ContractEquivalent(id) => self.authority.equivalences.get(id),
        }
    }

    /// This lease's node and its ancestors, tip first, walked in place.
    fn lineage(&self) -> impl Iterator<Item = &LeaseNode> + Clone + '_ {
        std::iter::successors(Some(self.node.as_ref()), |node| node.parent.as_deref())
    }

    pub(in crate::authority) fn lineage_serial_budget(&self) -> Option<&super::SerialMemoryBudget> {
        self.lineage_serial_budget_node().map(|(_, budget)| budget)
    }

    pub(super) fn lineage_serial_budget_node(&self) -> Option<(u64, &super::SerialMemoryBudget)> {
        std::iter::successors(Some(self.node.as_ref()), |node| node.parent.as_deref())
            .find_map(|node| node.serial_budget.as_ref().map(|budget| (node.id, budget)))
    }

    /// Reuse the invoking worker's slot for nested work. The child records one
    /// active worker against itself and descendants below the already-counted
    /// parent; newly retained memory is charged to every ancestor and process.
    /// An entry that finds no free slot runs inline on its own thread, so
    /// another run's occupancy never refuses it; only memory can.
    pub(crate) fn reserve_entry(
        &self,
        memory_bytes: u64,
    ) -> Result<ResourceReservation, LeaseDenial> {
        self.reserve_entry_with(Some(memory_bytes))
    }

    pub(crate) fn reserve_worker_entry(&self) -> Result<ResourceReservation, LeaseDenial> {
        self.reserve_entry_with(None)
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "Addresses serve live allocation lookup and custody; canonical order uses declared identity"
    )]
    fn reserve_entry_with(
        &self,
        memory_bytes: Option<u64>,
    ) -> Result<ResourceReservation, LeaseDenial> {
        let identity = Arc::as_ptr(&self.authority) as usize;
        let active = ACTIVE_WORKER.with(|workers| {
            workers
                .borrow()
                .last()
                .map(|(owner, node, _)| (*owner, node.id))
        });
        match active {
            Some((owner, active_node)) if owner == identity => {
                let Some(position) = self.lineage().position(|node| node.id == active_node) else {
                    return Err(LeaseDenial::refused(LeaseDenial::UnrelatedNestedLease));
                };
                let worker_nodes = ChargedLineage::prefix(&self.node, position);
                self.reserve::<RunInline>(0, worker_nodes, 1, memory_bytes)
            }
            // An owned serial backing is still a root: a nested entry may
            // borrow only its invoking lease's lineage, never another root.
            Some(_) => Err(LeaseDenial::refused(LeaseDenial::UnrelatedNestedLease)),
            None => {
                let worker_nodes = ChargedLineage::whole(&self.node);
                self.reserve::<RunInline>(1, worker_nodes, 1, memory_bytes)
            }
        }
    }

    pub(crate) fn try_reserve(
        &self,
        workers: usize,
        memory_bytes: u64,
    ) -> Result<ResourceReservation, SlotRefusal> {
        let worker_nodes = if workers == 0 {
            ChargedLineage::empty()
        } else {
            ChargedLineage::whole(&self.node)
        };
        self.reserve::<ClaimSlot>(workers, worker_nodes, workers, Some(memory_bytes))
    }

    pub(crate) fn try_reserve_workers(
        &self,
        workers: usize,
    ) -> Result<ResourceReservation, SlotRefusal> {
        let nodes = ChargedLineage::whole(&self.node);
        self.reserve::<ClaimSlot>(workers, nodes, workers, None)
    }

    pub(crate) fn reserve_retained_memory(
        &self,
        memory_bytes: u64,
    ) -> Result<ResourceReservation, LeaseDenial> {
        self.reserve::<RunInline>(0, ChargedLineage::empty(), 0, Some(memory_bytes))
    }

    /// Transfer the same live backing charge atomically to this lease.
    /// A refusal keeps the original lineage and admitted bytes.
    pub fn transfer_memory(
        &self,
        ticket: &mut ExecutionMemoryReservation,
    ) -> Result<(), LeaseDenial> {
        let bytes = ticket.bytes();
        ticket.take_over(Some(self), None, bytes)
    }

    pub(crate) fn pool(&self) -> &ThreadPool {
        self.authority
            .pool
            .as_ref()
            .expect("native posture requires a native pool")
    }
}

pub(crate) struct ActiveWorkerGuard;

impl Drop for ActiveWorkerGuard {
    fn drop(&mut self) {
        ACTIVE_WORKER.with(|active| {
            active.borrow_mut().pop().expect("balanced worker context");
        });
    }
}

impl AuthorityInner {
    fn next_id(&self) -> u64 {
        let mut ledger = self
            .ledger
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        ledger.next_id += 1;
        ledger.next_id
    }
}

#[cfg(test)]
pub(crate) use fixed_backing::ExecutionAllocationDenialKind;
