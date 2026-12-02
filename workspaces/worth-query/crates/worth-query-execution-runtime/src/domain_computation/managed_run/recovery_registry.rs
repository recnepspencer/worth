//! Instance-local recovery-handle live set (R8.29 / Q8.9).
//!
//! Owned by one application runtime and stamped with that runtime's authority
//! identity at construction. Registry slots are membership tokens local to one
//! instance â€” they are not cross-runtime authority. Slot allocation still
//! starts at `1` in every instance; recovery effect/inspect authority binds to
//! the runtime identity basis instead (Q8.20).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity;
use crate::domain_computation::runtime_time::WorthQueryRuntimeClock;
use worth_foundational::facade::RecoveryClaimDisposition;
use worth_runtime_world::facade::{CompositeCommitIdentity, ProductBranchIncarnation};

/// Authoritative commit identity claimed exactly once for recovery minting.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum WorthQueryRecoveryMintClaim {
    Home(worth_foundational::facade::DurableCompositeCommitIdentity),
    Memory {
        provider_runtime_instance_id: u64,
        world_owner: u64,
        commit_ordinal: u64,
    },
}
impl WorthQueryRecoveryMintClaim {
    pub fn new(provider_runtime_instance_id: u64, product_commit: CompositeCommitIdentity) -> Self {
        match product_commit.owner_identity().durable() {
            Some(owner) => Self::Home(
                worth_foundational::facade::DurableCompositeCommitIdentity::from_recorded(
                    owner,
                    product_commit.ordinal(),
                ),
            ),
            None => Self::Memory {
                provider_runtime_instance_id,
                world_owner: product_commit.owner_identity().get(),
                commit_ordinal: product_commit.ordinal(),
            },
        }
    }
}

/// The receipt's authoritative commit identity was already claimed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorthQueryRecoveryMintAlreadyClaimed;

/// Opaque registry slot. Not a public recovery identity and not Clone on the
/// handle path — only the registry retains membership.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct WorthQueryRecoveryRegistrySlot(u64);

impl WorthQueryRecoveryRegistrySlot {
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

struct RecoveryRegistryState {
    next_slot: u64,
    claimed_commits: HashSet<WorthQueryRecoveryMintClaim>,
    /// Which live slot holds which claim, so a relinquished attempt can give
    /// its claim back. Only `register_once` adds; every exit path removes.
    claims_by_slot: HashMap<WorthQueryRecoveryRegistrySlot, WorthQueryRecoveryMintClaim>,
    terminal_by_claim: HashMap<WorthQueryRecoveryMintClaim, RecoveryClaimDisposition>,
    live: BTreeMap<WorthQueryRecoveryRegistrySlot, Option<ProductBranchIncarnation>>,
    durable: HashMap<
        WorthQueryRecoveryRegistrySlot,
        worth_query_execution_contracts::facade::QueryRecordedRecoveryClaim,
    >,
    deferred: std::collections::BTreeMap<
        worth_foundational::facade::DurableRecoveryClaimIdentity,
        DeferredRecoveryDisposition,
    >,
    terminated: HashMap<WorthQueryRecoveryRegistrySlot, RecoveryClaimDisposition>,
}

impl RecoveryRegistryState {
    fn new() -> Self {
        Self {
            // Instance-local membership only. Cross-runtime uniqueness lives on
            // the registry's runtime authority identity, not this counter.
            next_slot: 1,
            claimed_commits: HashSet::new(),
            claims_by_slot: HashMap::new(),
            terminal_by_claim: HashMap::new(),
            live: BTreeMap::new(),
            durable: HashMap::new(),
            deferred: Default::default(),
            terminated: HashMap::new(),
        }
    }
}

/// Framework-owned recovery resource registry (managed-run family).
///
/// One instance per application runtime. Handles hold an `Arc` to the same
/// registry so Drop/consume remain correct without a process-global table.
///
/// The registry also carries the owning runtime's authorization clock. That is
/// what lets a handle re-check its own deadline without any transition growing
/// a clock parameter â€” freshness stays something the runtime samples, never
/// something a caller presents (R8.31).
pub struct WorthQueryRecoveryHandleRegistry {
    runtime_authority: WorthQueryRuntimeAuthorityIdentity,
    clock: Arc<WorthQueryRuntimeClock>,
    state: Mutex<RecoveryRegistryState>,
    minting: Mutex<()>,
    journal: std::sync::Weak<dyn crate::ports::RecoveryDispatchJournalPort>,
}

impl std::fmt::Debug for WorthQueryRecoveryHandleRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorthQueryRecoveryHandleRegistry")
            .field("runtime_authority", &self.runtime_authority)
            .finish_non_exhaustive()
    }
}

impl WorthQueryRecoveryHandleRegistry {
    /// Bind this registry to one concrete execution-runtime authority identity
    /// and that runtime's authorization clock.
    pub fn for_runtime(
        runtime_authority: WorthQueryRuntimeAuthorityIdentity,
        clock: Arc<WorthQueryRuntimeClock>,
        journal: std::sync::Weak<dyn crate::ports::RecoveryDispatchJournalPort>,
    ) -> Self {
        Self {
            runtime_authority,
            clock,
            journal,
            state: Mutex::new(RecoveryRegistryState::new()),
            minting: Mutex::new(()),
        }
    }

    /// Runtime authority identity this registry belongs to (Q8.20).
    pub fn runtime_authority(&self) -> WorthQueryRuntimeAuthorityIdentity {
        self.runtime_authority
    }

    /// The owning runtime's authorization clock (R8.31). Not a caller lane â€”
    /// `WorthQueryRuntimeClock` is crate-private and samples itself.
    pub fn clock(&self) -> &WorthQueryRuntimeClock {
        &self.clock
    }

    /// Serialize new claims with branch transfer. Terminal transitions may drain
    /// concurrently because they can only remove a reason to refuse.
    pub fn lock_minting(&self) -> std::sync::MutexGuard<'_, ()> {
        self.minting.lock().expect("recovery minting lock")
    }

    pub fn has_live_claim_on(&self, branch: ProductBranchIncarnation) -> bool {
        self.state
            .lock()
            .expect("recovery registry lock")
            .live
            .values()
            .any(|held| *held == Some(branch))
    }

    /// Atomically claim one commit and register its sole recovery resource.
    pub fn register_once(
        &self,
        claim: WorthQueryRecoveryMintClaim,
        branch: Option<ProductBranchIncarnation>,
    ) -> Result<WorthQueryRecoveryRegistrySlot, WorthQueryRecoveryMintAlreadyClaimed> {
        let mut state = self.state.lock().expect("recovery registry lock");
        if !state.claimed_commits.insert(claim.clone()) {
            return Err(WorthQueryRecoveryMintAlreadyClaimed);
        }
        let slot = WorthQueryRecoveryRegistrySlot(state.next_slot);
        state.next_slot = state.next_slot.saturating_add(1);
        state.claims_by_slot.insert(slot, claim);
        state.live.insert(slot, branch);
        Ok(slot)
    }

    pub fn claim_state(
        &self,
        claim: &WorthQueryRecoveryMintClaim,
    ) -> Result<
        (bool, Option<RecoveryClaimDisposition>),
        worth_query_execution_contracts::facade::QueryDispatchJournalDenial,
    > {
        if let Some(recorded) = self.journal_claim_state(claim)? {
            return Ok(recorded);
        }
        let state = self.state.lock().expect("recovery registry lock");
        Ok((
            state.claimed_commits.contains(claim),
            state.terminal_by_claim.get(claim).copied(),
        ))
    }

    /// Retire a slot *without* consuming the recovery it stands for.
    ///
    /// The mint claim goes back, so the receipt â€” cloneable historical evidence
    /// the holder still has â€” can mint a fresh handle and the attempt can be
    /// made again with correct authority. The slot still leaves the live set
    /// exactly once, atomically, under the same lock that releases the claim.
    ///
    /// Returns `false` for a slot that is not live, which is what keeps an
    /// already-terminal handle from resurrecting a spent commit: `ensure_live`
    /// denies, the denial relinquishes, and there is nothing to give back.
    ///
    /// Unlike [`mark_recovery_terminal`] this records no `terminated` entry. A
    /// relinquished slot is unobservable â€” its handle is gone, `terminal_of` is
    /// reached only from `consume` and `Drop`, and a retry gets a fresh slot â€”
    /// so an entry would be pure residue. It would also be residue a caller
    /// controls: retrying a denied transition in a loop is the one path that can
    /// produce unboundedly many slots for a single commit.
    pub fn relinquish(&self, slot: WorthQueryRecoveryRegistrySlot) -> bool {
        let mut state = self.state.lock().expect("recovery registry lock");
        if state.live.remove(&slot).is_none() {
            return false;
        }
        if let Some(claim) = state.claims_by_slot.remove(&slot) {
            state.claimed_commits.remove(&claim);
        }
        if let Some(recorded) = state.durable.remove(&slot) {
            state
                .deferred
                .entry(recorded.identity)
                .or_insert(DeferredRecoveryDisposition {
                    recorded,
                    terminal: RecoveryClaimDisposition::Relinquished,
                });
        }
        true
    }

    /// Liveness of a slot the asker already holds.
    ///
    /// This observation remains inside the execution owner.
    pub fn is_live(&self, slot: WorthQueryRecoveryRegistrySlot) -> bool {
        self.state
            .lock()
            .expect("recovery registry lock")
            .live
            .contains_key(&slot)
    }

    /// Every live slot in this instance â€” including slots belonging to handles
    /// the asker does not hold. This is what turns a slot-addressed terminal
    /// into a cross-holder one, so it is fixture-only; no production path needs
    /// to ask the question, and clippy confirms it (the method is dead code in
    /// a build without this gate).
    pub fn enumerate_live(&self) -> Vec<WorthQueryRecoveryRegistrySlot> {
        let mut slots: Vec<_> = self
            .state
            .lock()
            .expect("recovery registry lock")
            .live
            .keys()
            .copied()
            .collect();
        slots.sort_unstable_by_key(|slot| slot.0);
        slots
    }

    pub fn terminal_of(
        &self,
        slot: WorthQueryRecoveryRegistrySlot,
    ) -> Option<RecoveryClaimDisposition> {
        self.state
            .lock()
            .expect("recovery registry lock")
            .terminated
            .get(&slot)
            .copied()
    }

    /// Leak detection: no live handle may remain after the named terminals.
    pub fn assert_no_live_handles(&self) {
        let live = self.enumerate_live();
        assert!(
            live.is_empty(),
            "recovery handles leaked from terminal paths: {live:?}"
        );
    }
}

mod court_doors_for_test;
mod recorded_observation;

mod durable;
pub use durable::DeferredRecoveryDisposition;

/// Records a real terminal for the slot carried by the consuming recovery
/// handle. This operation stays in the execution-internal ports facade.
pub fn mark_recovery_terminal(
    registry: &WorthQueryRecoveryHandleRegistry,
    slot: WorthQueryRecoveryRegistrySlot,
    terminal: RecoveryClaimDisposition,
) -> bool {
    let mut state = registry.state.lock().expect("recovery registry lock");
    if state.live.remove(&slot).is_some() {
        // The claim itself stays in `claimed_commits`: this slot reached a
        // real terminal, so the commit's one recovery was exercised and no
        // second handle may be minted for it. Only `relinquish` gives a
        // claim back.
        if let Some(claim) = state.claims_by_slot.remove(&slot) {
            state.terminal_by_claim.insert(claim, terminal);
        }
        if let Some(recorded) = state.durable.remove(&slot) {
            state
                .deferred
                .entry(recorded.identity)
                .or_insert(DeferredRecoveryDisposition { recorded, terminal });
        }
        state.terminated.insert(slot, terminal);
        true
    } else {
        false
    }
}
