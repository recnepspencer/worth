//! A planned head move: its published reachability and the keys it changes.
use super::{BranchSelection, Effect, ReachabilityChange};
use std::collections::HashSet;
use std::hash::Hash;

/// Keys whose reduced value may change: touched keys, or every key of a
/// selection a fork inherits or a retirement releases, enumerated on demand.
pub(super) enum Changed<K, C> {
    Keys(HashSet<K>),
    All(BranchSelection<K, C>),
}

/// A planned head move, complete before publication.
#[must_use = "a plan is installed after publication or abandoned"]
pub struct HeadMovePlan<B, H, K, C> {
    pub(super) epoch: u64,
    pub(super) branch: B,
    pub(super) effect: Effect<H, K, C>,
    pub(super) reachability: Vec<ReachabilityChange<H>>,
    pub(super) changed: Changed<K, C>,
}

impl<B, H, K: Clone + Eq + Hash, C: Clone + PartialEq> HeadMovePlan<B, H, K, C> {
    pub fn branch(&self) -> &B {
        &self.branch
    }

    /// Exact head multiplicity transitions published with the move.
    pub fn reachability(&self) -> &[ReachabilityChange<H>] {
        &self.reachability
    }

    /// Keys whose reduced cross-branch value may differ after the move. A
    /// fork or retirement enumerates its selection only when asked.
    pub fn changed_keys(&self) -> impl Iterator<Item = &K> {
        let (keys, all) = match &self.changed {
            Changed::Keys(keys) => (Some(keys), None),
            Changed::All(selection) => (None, Some(selection)),
        };
        keys.into_iter()
            .flatten()
            .chain(all.into_iter().flat_map(BranchSelection::keys))
    }
}
