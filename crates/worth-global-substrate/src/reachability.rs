use std::collections::HashMap;
use std::hash::Hash;
use std::num::NonZeroUsize;

/// Derived counts of active branches referencing each key.
///
/// The caller supplies membership changes, including inherited memberships
/// when they leave the active branch set. A delta makes the complete
/// post-publication count available before applying any changes.
pub struct CrossBranchReachability<K> {
    counts: HashMap<K, usize>,
}

impl<K> Default for CrossBranchReachability<K> {
    fn default() -> Self {
        Self {
            counts: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachabilityDenial {
    CountExhausted,
    MembershipMissing,
    ReplayBaseMismatch,
    DuplicateReplayKey,
    StillReferencedByBranches(NonZeroUsize),
}

/// One key changing its active membership count at a publication boundary.
#[derive(Debug, PartialEq, Eq)]
pub struct ReachabilityChange<K> {
    pub key: K,
    pub before: usize,
    pub after: usize,
}

impl<K> ReachabilityChange<K> {
    pub const fn is_reclaimable(&self) -> bool {
        self.before != 0 && self.after == 0
    }
}

/// The complete checked result of a membership update, prior to settlement.
pub struct PreparedReachability<'index, K> {
    index: &'index mut CrossBranchReachability<K>,
    changes: HashMap<K, (usize, usize)>,
}

impl<K: Eq + Hash> CrossBranchReachability<K> {
    pub fn referenced_by(&self, key: &K) -> usize {
        self.counts.get(key).copied().unwrap_or(0)
    }

    /// Checks the selected Home-wide count before an owner deletes a key.
    pub fn require_unreferenced(&self, key: &K) -> Result<(), ReachabilityDenial> {
        match NonZeroUsize::new(self.referenced_by(key)) {
            Some(count) => Err(ReachabilityDenial::StillReferencedByBranches(count)),
            None => Ok(()),
        }
    }

    /// Recounts all active branch memberships. The input supplies each
    /// (active branch, key) membership once.
    pub fn rebuild(memberships: impl IntoIterator<Item = K>) -> Result<Self, ReachabilityDenial> {
        let mut rebuilt = Self::default();
        for key in memberships {
            let count = rebuilt.counts.entry(key).or_default();
            *count = count
                .checked_add(1)
                .ok_or(ReachabilityDenial::CountExhausted)?;
        }
        Ok(rebuilt)
    }

    /// Compares a retained cache with an independent recount of active heads.
    /// Hash iteration order cannot affect the result.
    pub fn agrees_with_rebuild(&self, rebuilt: &Self) -> bool {
        self.counts == rebuilt.counts
    }

    /// Checks a decoded durable delta without applying a partial record.
    /// A duplicate key or a predecessor count mismatch refuses the record.
    pub fn prepare_replay(
        &mut self,
        changes: impl IntoIterator<Item = ReachabilityChange<K>>,
    ) -> Result<PreparedReachability<'_, K>, ReachabilityDenial> {
        let mut selected = HashMap::new();
        for change in changes {
            if self.referenced_by(&change.key) != change.before {
                return Err(ReachabilityDenial::ReplayBaseMismatch);
            }
            if selected
                .insert(change.key, (change.before, change.after))
                .is_some()
            {
                return Err(ReachabilityDenial::DuplicateReplayKey);
            }
        }
        Ok(PreparedReachability {
            index: self,
            changes: selected,
        })
    }

    /// The owned count transitions of `prepare`, to be installed later with
    /// `prepare_replay`, which refuses them if the counts moved meanwhile.
    pub fn plan_changes(
        &mut self,
        additions: impl IntoIterator<Item = K>,
        removals: impl IntoIterator<Item = K>,
    ) -> Result<Vec<ReachabilityChange<K>>, ReachabilityDenial> {
        Ok(self
            .prepare(additions, removals)?
            .changes
            .into_iter()
            .map(|(key, (before, after))| ReachabilityChange { key, before, after })
            .collect())
    }

    /// Plans additions and removals against the same selected state.
    /// Additions cover transfers before any removals take effect.
    pub fn prepare(
        &mut self,
        additions: impl IntoIterator<Item = K>,
        removals: impl IntoIterator<Item = K>,
    ) -> Result<PreparedReachability<'_, K>, ReachabilityDenial> {
        let mut changed = HashMap::<K, usize>::new();
        for key in additions {
            let current = self.referenced_by(&key);
            let after = changed.entry(key).or_insert(current);
            *after = after
                .checked_add(1)
                .ok_or(ReachabilityDenial::CountExhausted)?;
        }
        for key in removals {
            let current = self.referenced_by(&key);
            let after = changed.entry(key).or_insert(current);
            *after = after
                .checked_sub(1)
                .ok_or(ReachabilityDenial::MembershipMissing)?;
        }
        let changes = changed
            .into_iter()
            .filter_map(|(key, after)| {
                let before = self.referenced_by(&key);
                (before != after).then_some((key, (before, after)))
            })
            .collect();
        Ok(PreparedReachability {
            index: self,
            changes,
        })
    }
}

impl<K: Eq + Hash> PreparedReachability<'_, K> {
    /// The changed counts. Order is unspecified.
    pub fn changes(&self) -> impl Iterator<Item = ReachabilityChange<&K>> {
        self.changes
            .iter()
            .map(|(key, &(before, after))| ReachabilityChange { key, before, after })
    }

    pub fn referenced_by(&self, key: &K) -> usize {
        self.changes
            .get(key)
            .map_or_else(|| self.index.referenced_by(key), |&(_, after)| after)
    }

    /// Installs a prepared update after publication succeeds. Dropping the
    /// preparation leaves the previous counts intact.
    pub fn install(self) {
        for (key, (_, after)) in self.changes {
            if after == 0 {
                self.index.counts.remove(&key);
            } else {
                self.index.counts.insert(key, after);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transfer_preserves_positivity_and_only_a_final_removal_reclaims() {
        let mut index = CrossBranchReachability::default();
        index.prepare(["key"], []).unwrap().install();
        let transfer = index.prepare(["key"], ["key"]).unwrap();
        assert_eq!(transfer.referenced_by(&"key"), 1);
        assert!(transfer.changes().next().is_none());
        transfer.install();

        let removal = index.prepare([], ["key"]).unwrap();
        assert!(removal.changes().next().unwrap().is_reclaimable());
        drop(removal);
        assert_eq!(index.referenced_by(&"key"), 1);

        index.prepare([], ["key"]).unwrap().install();
        assert_eq!(index.referenced_by(&"key"), 0);
    }

    #[test]
    fn a_recount_matches_final_active_memberships_after_movement() {
        let mut live = CrossBranchReachability::rebuild(["common", "common", "gone"]).unwrap();
        live.prepare(["common", "new"], ["common", "gone"])
            .unwrap()
            .install();
        let independent = CrossBranchReachability::rebuild(["new", "common", "common"]).unwrap();
        assert!(live.agrees_with_rebuild(&independent));
        let stale = CrossBranchReachability::rebuild(["new", "common", "gone"]).unwrap();
        assert!(!live.agrees_with_rebuild(&stale));
    }

    #[test]
    fn deleting_a_referenced_key_reports_the_active_branch_count() {
        let mut index = CrossBranchReachability::rebuild(["key", "key"]).unwrap();
        assert_eq!(
            index.require_unreferenced(&"key"),
            Err(ReachabilityDenial::StillReferencedByBranches(
                NonZeroUsize::new(2).unwrap()
            ))
        );
        index.prepare([], ["key", "key"]).unwrap().install();
        assert_eq!(index.require_unreferenced(&"key"), Ok(()));
    }

    #[test]
    fn replay_refuses_an_inconsistent_record_without_installing_its_prefix() {
        let mut recovered = CrossBranchReachability::rebuild(["old"]).unwrap();
        let change = |key, before, after| ReachabilityChange { key, before, after };
        assert!(matches!(
            recovered.prepare_replay([change("new", 0, 1), change("old", 2, 0)]),
            Err(ReachabilityDenial::ReplayBaseMismatch)
        ));
        assert!(matches!(
            recovered.prepare_replay([change("new", 0, 1), change("new", 0, 2)]),
            Err(ReachabilityDenial::DuplicateReplayKey)
        ));
        assert_eq!(recovered.referenced_by(&"new"), 0);
        assert_eq!(recovered.referenced_by(&"old"), 1);
        recovered
            .prepare_replay([change("new", 0, 1), change("old", 1, 0)])
            .unwrap()
            .install();
        assert!(recovered.agrees_with_rebuild(&CrossBranchReachability::rebuild(["new"]).unwrap()));
    }

    #[test]
    fn a_missing_membership_refuses_the_complete_delta() {
        let mut index = CrossBranchReachability::default();
        assert!(matches!(
            index.prepare(["new"], ["missing"]),
            Err(ReachabilityDenial::MembershipMissing)
        ));
        assert_eq!(index.referenced_by(&"new"), 0);
    }
}
