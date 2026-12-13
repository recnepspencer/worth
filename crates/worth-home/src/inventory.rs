//! Identity and durable head of a checkpoint inventory.
use std::sync::Arc;
use worth_id::{CommitId, Derivation, Domain, HomeId};
use worth_relational::{DbRoot, DurabilityPolicy, Error, MAIN};
use worth_store::RootPin;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Inventory {
    Trace,
    Backup,
    Replica,
}

pub(super) struct PublishedCut {
    pub lsn: u64,
    pub pin: Arc<RootPin>,
    pub generation: u64,
    pub authority_floor: i64,
}

pub(super) fn durable_main(root: &DbRoot) -> Result<CommitId, Error> {
    if root.branches.values().any(|branch| {
        branch.durability == DurabilityPolicy::MemoryOnly
            || branch.gesture.is_some()
            || branch.gesture_of.is_some()
    }) {
        return Err(Error::SpeculativeBranches);
    }
    Ok(root
        .branches
        .get(&MAIN)
        .ok_or(Error::UnknownBranch(MAIN))?
        .head)
}

pub fn recovery_release(name: &str, version: u16, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryBase)
        .framed(b"release")
        .fixed(&deployment)
        .framed(name.as_bytes())
        .fixed(&version.to_le_bytes())
        .finish()
}

pub fn recovery_lineage(home: HomeId, deployment: [u8; 32]) -> [u8; 32] {
    Derivation::new(Domain::RecoveryLineage)
        .fixed(&home.to_bytes())
        .fixed(&deployment)
        .finish()
}
