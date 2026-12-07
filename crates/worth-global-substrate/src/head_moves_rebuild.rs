//! Reconstruction from authoritative heads, run when the owner opens or
//! recovers, and the recount that checks a retained cache without trusting it.
use super::{Active, BranchSelection, CrossBranchHeads, CrossBranchReachability, HeadMoveDenial};
use std::hash::Hash;

impl<B, H, K, C> CrossBranchHeads<B, H, K, C>
where
    B: Clone + Eq + Hash,
    H: Clone + Eq + Hash,
    K: Clone + Eq + Hash,
    C: Clone + PartialEq,
{
    /// Rebuilds from each active reference's fully mapped head. References
    /// sharing a branch keep the first listed head. This is a reconstructive
    /// operation, run when the owner opens or recovers.
    pub fn rebuild(
        heads: impl IntoIterator<Item = (B, H, BranchSelection<K, C>)>,
    ) -> Result<Self, HeadMoveDenial> {
        let mut rebuilt = Self::default();
        for (branch, head, selection) in heads {
            rebuilt.retained.insert(head.clone(), selection.fork());
            rebuilt
                .branches
                .entry(branch)
                .and_modify(|active| active.holders += 1)
                .or_insert(Active {
                    head,
                    selection,
                    holders: 1,
                });
        }
        rebuilt.reachability = rebuilt.recount()?;
        Ok(rebuilt)
    }

    /// Recounts each active branch's selected head without trusting the cache.
    pub fn recount(&self) -> Result<CrossBranchReachability<H, K, C>, HeadMoveDenial> {
        let selected = self
            .branches
            .values()
            .map(|active| (active.head.clone(), active.selection.fork()));
        CrossBranchReachability::rebuild(selected).map_err(HeadMoveDenial::Reachability)
    }
}
