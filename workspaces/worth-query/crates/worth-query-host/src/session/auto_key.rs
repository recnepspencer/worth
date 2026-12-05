//! Deterministic, restart-safe auto idempotency key derivation rooted purely
//! in canonical durable branch and commit identity components (never process
//! owner ordinals, live incarnation fences, or wall-clock samples).
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution::facade::{
    application_contribution::WorthQueryAdvancementPhase,
    primary_graph::{
        WorthQueryPrimaryGraphApplicationRuntime, WorthQueryProductBranchAdmissionDenial,
    },
    product::WorthQueryProductBranch,
};

/// Maximum deterministic probes when skipping already-occupied keys.
/// Bounded so cumulative probing inside one metered request exhausts cleanly
/// into `AutoIdempotencyKeysExhausted` within the default host work ceiling.
pub(crate) const MAX_AUTO_KEY_PROBES: u64 = 64;

/// Concurrent automatic submissions reserve disjoint probe ranges. An
/// isolated submission starts at zero, including after a Directory reopen.
#[derive(Default)]
pub(crate) struct AutoKeyClaims(Mutex<AutoKeyClaimState>);

#[derive(Default)]
struct AutoKeyClaimState {
    in_flight: u64,
    next_probe: u64,
}

pub(crate) struct AutoKeyClaim<'home> {
    claims: &'home AutoKeyClaims,
    first_probe: u64,
}

impl AutoKeyClaims {
    pub(crate) fn claim(&self) -> Option<AutoKeyClaim<'_>> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let first_probe = state.next_probe;
        state.next_probe = first_probe.checked_add(MAX_AUTO_KEY_PROBES)?;
        state.in_flight += 1;
        Some(AutoKeyClaim {
            claims: self,
            first_probe,
        })
    }
}

impl AutoKeyClaim<'_> {
    pub(crate) fn probes(&self) -> std::ops::Range<u64> {
        self.first_probe..self.first_probe + MAX_AUTO_KEY_PROBES
    }
}

impl Drop for AutoKeyClaim<'_> {
    fn drop(&mut self) {
        let mut state = self.claims.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.in_flight -= 1;
        if state.in_flight == 0 {
            state.next_probe = 0;
        }
    }
}

/// Deterministic restart-safe auto idempotency key derivation for
/// [`WorthQueryHostSession::run`](super::WorthQueryHostSession::run).
///
/// Keys are derived from canonical durable branch and commit coordinates plus
/// a deterministic probe index, never from wall-clock samples or live process
/// owner/incarnation fences.
pub trait WorthQueryAutoIdempotencyKey: Sized {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self;
}

fn hash_seed_and_probe(seed: [u8; 32], domain: &[u8], probe: u64) -> (u64, u64) {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(seed);
    hasher.update(probe.to_le_bytes());
    let digest = hasher.finalize();
    let mut hi_bytes = [0u8; 8];
    let mut lo_bytes = [0u8; 8];
    hi_bytes.copy_from_slice(&digest[0..8]);
    lo_bytes.copy_from_slice(&digest[8..16]);
    (u64::from_le_bytes(hi_bytes), u64::from_le_bytes(lo_bytes))
}

impl WorthQueryAutoIdempotencyKey for u64 {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        let (hi, _) = hash_seed_and_probe(seed, b"worth.auto-key.u64.v1", probe);
        hi.max(1)
    }
}

impl WorthQueryAutoIdempotencyKey for i64 {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        let (hi, _) = hash_seed_and_probe(seed, b"worth.auto-key.i64.v1", probe);
        ((hi & (i64::MAX as u64)).max(1)) as i64
    }
}

impl WorthQueryAutoIdempotencyKey for u128 {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        let (hi, lo) = hash_seed_and_probe(seed, b"worth.auto-key.u128.v1", probe);
        ((u128::from(hi) << 64) | u128::from(lo)).max(1)
    }
}

impl WorthQueryAutoIdempotencyKey for String {
    fn derive_auto_key(seed: [u8; 32], probe: u64) -> Self {
        let (hi, lo) = hash_seed_and_probe(seed, b"worth.auto-key.str.v1", probe);
        format!("worth-auto-{hi:016x}-{lo:016x}")
    }
}

/// Computes the canonical 32-byte seed purely from durable branch/commit
/// components — never hashing process owner ordinals, live incarnation fences,
/// or `Debug` formatting.
pub(crate) fn durable_branch_seed_in_advancement<Schema: ApplicationSchema>(
    graph: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    branch: WorthQueryProductBranch,
    phase: &WorthQueryAdvancementPhase<'_>,
) -> Result<[u8; 32], WorthQueryProductBranchAdmissionDenial> {
    let product = graph.on_branch(branch).admit_lease(phase)?;
    let branch_name = product.branch_identity().name().as_str();
    let lifecycle_ordinal = product.lifecycle_incarnation().ordinal();
    let reference_generation = product.reference_generation().get();
    let commit_ordinal = product.selected_commit().ordinal();

    let mut hasher = Sha256::new();
    hasher.update(b"worth.durable-branch-seed.v2");
    hasher.update((branch_name.len() as u64).to_le_bytes());
    hasher.update(branch_name.as_bytes());
    hasher.update(lifecycle_ordinal.to_le_bytes());
    hasher.update(reference_generation.to_le_bytes());
    hasher.update(commit_ordinal.to_le_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    Ok(out)
}
