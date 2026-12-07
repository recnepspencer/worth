//! What the engine keeps beyond its active branches: retained heads that
//! navigation and forks select, and keys pinned unreferenced while a global
//! owner deletes the record they name.
use super::{BranchSelection, CrossBranchHeads, HeadMoveDenial, ReachabilityDenial};
use std::hash::Hash;

impl<B, H, K, C> CrossBranchHeads<B, H, K, C>
where
    B: Clone + Eq + Hash,
    H: Clone + Eq + Hash,
    K: Clone + Eq + Hash,
    C: Clone + PartialEq,
{
    /// Whether `head`'s selection is retained for navigation and forks.
    pub fn is_retained(&self, head: &H) -> bool {
        self.retained.contains_key(head)
    }

    /// Retains a head mapped from its authoritative rows, such as a commit
    /// selected before the projection was installed.
    pub fn retain(&mut self, head: H, selection: BranchSelection<K, C>) {
        self.retained.entry(head).or_insert(selection);
    }

    /// Releases retained heads that history can no longer select. A live
    /// head's selection stays with the reachability it is counted in.
    pub fn release_heads<'a>(&mut self, heads: impl IntoIterator<Item = &'a H>)
    where
        H: 'a,
    {
        for head in heads {
            self.retained.remove(head);
        }
    }

    /// Pins `key` unreferenced: refused with `StillReferencedByBranches(n)`
    /// while `n` active branches reference it, and with `EpochConflict` while
    /// a planned move is unsettled. Until every pin is released with
    /// `unpin`, each move that would reference the key refuses `KeyPinned`.
    pub fn pin_unreferenced(&mut self, key: K) -> Result<(), HeadMoveDenial> {
        self.admit()?;
        self.reachability
            .require_unreferenced(&key)
            .map_err(HeadMoveDenial::Reachability)?;
        let holders = self.pinned.entry(key).or_default();
        *holders = holders.checked_add(1).ok_or(HeadMoveDenial::Reachability(
            ReachabilityDenial::CountExhausted,
        ))?;
        Ok(())
    }

    /// Releases one pin; the key stays pinned while another holder remains.
    pub fn unpin(&mut self, key: &K) {
        if let Some(holders) = self.pinned.get_mut(key) {
            *holders -= 1;
            if *holders == 0 {
                self.pinned.remove(key);
            }
        }
    }

    /// O(pinned keys): a successor selection may not reference a pinned key.
    pub(super) fn refuse_pinned(&self, next: &BranchSelection<K, C>) -> Result<(), HeadMoveDenial> {
        match self
            .pinned
            .keys()
            .any(|key| !next.contributions(key).is_empty())
        {
            true => Err(HeadMoveDenial::KeyPinned),
            false => Ok(()),
        }
    }
}

impl HeadMoveDenial {
    /// The active branches still referencing a key a pin was refused for.
    pub const fn still_referenced_by(&self) -> Option<std::num::NonZeroUsize> {
        match self {
            Self::Reachability(ReachabilityDenial::StillReferencedByBranches(count)) => {
                Some(*count)
            }
            _ => None,
        }
    }
}
