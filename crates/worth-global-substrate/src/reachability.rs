use super::BranchSelection;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::num::NonZeroUsize;

/// Home-wide reachability derived from the live heads.
///
/// Each live head records how many active branches select it. A key's count
/// is the number of active branches whose selected head references it, so a
/// fork onto a live head changes one multiplicity and no per-key count.
pub struct CrossBranchReachability<H, K, C> {
    live: HashMap<H, LiveHead<K, C>>,
}

struct LiveHead<K, C> {
    selection: BranchSelection<K, C>,
    branches: NonZeroUsize,
}

impl<H, K, C> Default for CrossBranchReachability<H, K, C> {
    fn default() -> Self {
        Self {
            live: HashMap::new(),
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

/// One live head changing the number of active branches selecting it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReachabilityChange<H> {
    pub head: H,
    pub before: usize,
    pub after: usize,
}

impl<H, K, C> CrossBranchReachability<H, K, C>
where
    H: Clone + Eq + Hash,
    K: Clone + Eq + Hash,
    C: Clone + PartialEq,
{
    /// The active branches selecting `head`.
    pub fn branches_selecting(&self, head: &H) -> usize {
        self.live.get(head).map_or(0, |live| live.branches.get())
    }

    /// Each live head and its active branch count. Order is unspecified.
    pub fn heads(&self) -> impl Iterator<Item = (&H, usize)> {
        self.live
            .iter()
            .map(|(head, live)| (head, live.branches.get()))
    }

    /// The active branches referencing `key`: O(live heads).
    pub fn referenced_by(&self, key: &K) -> usize {
        self.live
            .values()
            .filter(|live| !live.selection.contributions(key).is_empty())
            .map(|live| live.branches.get())
            .sum()
    }

    /// Checks the Home-wide count before an owner deletes a key.
    pub fn require_unreferenced(&self, key: &K) -> Result<(), ReachabilityDenial> {
        match NonZeroUsize::new(self.referenced_by(key)) {
            Some(count) => Err(ReachabilityDenial::StillReferencedByBranches(count)),
            None => Ok(()),
        }
    }

    /// Counts each active branch's selected head once.
    pub fn rebuild(
        selected: impl IntoIterator<Item = (H, BranchSelection<K, C>)>,
    ) -> Result<Self, ReachabilityDenial> {
        let mut rebuilt = Self::default();
        for (head, selection) in selected {
            let change = ReachabilityChange {
                before: rebuilt.branches_selecting(&head),
                after: rebuilt.branches_selecting(&head) + 1,
                head,
            };
            rebuilt.install([change], Some(&selection))?;
        }
        Ok(rebuilt)
    }

    /// Compares head multiplicities with an independent rebuild.
    pub fn agrees_with_rebuild(&self, rebuilt: &Self) -> bool {
        self.live.len() == rebuilt.live.len()
            && self
                .heads()
                .all(|(head, count)| rebuilt.branches_selecting(head) == count)
    }

    /// One branch leaving `from` and selecting `to`, as published counts.
    /// The branch counts before and after each head are exact.
    pub fn plan_move(
        &self,
        from: Option<&H>,
        to: Option<&H>,
    ) -> Result<Vec<ReachabilityChange<H>>, ReachabilityDenial> {
        if from == to {
            return Ok(Vec::new());
        }
        let mut changes = Vec::with_capacity(2);
        if let Some(head) = from {
            let before = self.branches_selecting(head);
            changes.push(ReachabilityChange {
                head: head.clone(),
                before,
                after: before
                    .checked_sub(1)
                    .ok_or(ReachabilityDenial::MembershipMissing)?,
            });
        }
        if let Some(head) = to {
            let before = self.branches_selecting(head);
            changes.push(ReachabilityChange {
                head: head.clone(),
                before,
                after: before
                    .checked_add(1)
                    .ok_or(ReachabilityDenial::CountExhausted)?,
            });
        }
        Ok(changes)
    }

    /// Installs published counts. A predecessor mismatch or a duplicate head
    /// refuses the whole record before any count changes; a head entering the
    /// live set takes `entering` as its selection.
    pub fn install(
        &mut self,
        changes: impl IntoIterator<Item = ReachabilityChange<H>>,
        entering: Option<&BranchSelection<K, C>>,
    ) -> Result<(), ReachabilityDenial> {
        let changes: Vec<_> = changes.into_iter().collect();
        let mut seen = HashSet::with_capacity(changes.len());
        for change in &changes {
            if self.branches_selecting(&change.head) != change.before {
                return Err(ReachabilityDenial::ReplayBaseMismatch);
            }
            if !seen.insert(&change.head) {
                return Err(ReachabilityDenial::DuplicateReplayKey);
            }
            if change.before == 0 && change.after != 0 && entering.is_none() {
                return Err(ReachabilityDenial::MembershipMissing);
            }
        }
        for change in changes {
            match (
                NonZeroUsize::new(change.after),
                self.live.get_mut(&change.head),
            ) {
                (None, _) => drop(self.live.remove(&change.head)),
                (Some(branches), Some(live)) => live.branches = branches,
                (Some(branches), None) => {
                    let selection = entering.expect("checked above").fork();
                    self.live.insert(
                        change.head,
                        LiveHead {
                            selection,
                            branches,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use worth_foundational::facade::{EntityId, PartitionId};

    type Reach = CrossBranchReachability<u32, &'static str, ()>;

    fn selecting(keys: &[&'static str]) -> BranchSelection<&'static str, ()> {
        let deltas = keys
            .iter()
            .enumerate()
            .map(|(slot, key)| (EntityId::new(PartitionId::main(), slot as u64, 0), *key));
        BranchSelection::default()
            .plan_entity_deltas(deltas, |_, key| Some((*key, ())))
            .unwrap()
            .next
    }

    #[test]
    fn forking_onto_a_live_head_changes_one_multiplicity_and_every_key_count() {
        let mut reach = Reach::rebuild([(1, selecting(&["a", "b"]))]).unwrap();
        let fork = reach.plan_move(None, Some(&1)).unwrap();
        assert_eq!(
            fork,
            vec![ReachabilityChange {
                head: 1,
                before: 1,
                after: 2
            }]
        );
        reach.install(fork, None).unwrap();
        assert_eq!(reach.referenced_by(&"a"), 2);
        assert_eq!(reach.referenced_by(&"b"), 2);
        assert_eq!(reach.referenced_by(&"c"), 0);
    }

    #[test]
    fn deleting_a_referenced_key_reports_the_active_branch_count() {
        let reach = Reach::rebuild([(1, selecting(&["k"])), (2, selecting(&["k"]))]).unwrap();
        assert_eq!(
            reach.require_unreferenced(&"k"),
            Err(ReachabilityDenial::StillReferencedByBranches(
                NonZeroUsize::new(2).unwrap()
            ))
        );
        assert_eq!(reach.require_unreferenced(&"other"), Ok(()));
    }

    #[test]
    fn an_inconsistent_record_installs_no_prefix() {
        let mut reach = Reach::rebuild([(1, selecting(&["k"]))]).unwrap();
        let change = |head, before, after| ReachabilityChange {
            head,
            before,
            after,
        };
        let entering = selecting(&["n"]);
        assert_eq!(
            reach.install([change(2, 0, 1), change(1, 2, 0)], Some(&entering)),
            Err(ReachabilityDenial::ReplayBaseMismatch)
        );
        assert_eq!(
            reach.install([change(2, 0, 1), change(2, 0, 1)], Some(&entering)),
            Err(ReachabilityDenial::DuplicateReplayKey)
        );
        assert_eq!(
            reach.install([change(2, 0, 1)], None),
            Err(ReachabilityDenial::MembershipMissing)
        );
        assert_eq!(reach.referenced_by(&"n"), 0);
        reach
            .install([change(2, 0, 1), change(1, 1, 0)], Some(&entering))
            .unwrap();
        let rebuilt = Reach::rebuild([(2, selecting(&["n"]))]).unwrap();
        assert!(reach.agrees_with_rebuild(&rebuilt));
        assert!(!reach.agrees_with_rebuild(&Reach::default()));
    }
}
