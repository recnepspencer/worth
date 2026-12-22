//! Which commits a history no longer holds, within a read budget.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::CommitId;

use super::history::CommitGraph;
use crate::Error;

/// Takes `reads` from `budget`, or none of them.
fn spend(budget: &mut usize, reads: usize) -> bool {
    let left = budget.checked_sub(reads);
    *budget = left.unwrap_or(*budget);
    left.is_some()
}

impl CommitGraph {
    /// The commits of `wanted` proven to be in no history of `tips`. Every
    /// commit looked up, wanted or walked, takes one of `budget` first. A
    /// commit the graph does not retain is in none. A commit's generation
    /// exceeds its parents', so a walk of the tips by falling generation has
    /// passed every commit newer than the one it reads; whatever the budget
    /// leaves undecided is left out.
    pub(crate) fn unreached(
        &self,
        tips: &BTreeSet<CommitId>,
        wanted: &BTreeSet<CommitId>,
        budget: &mut usize,
    ) -> Result<BTreeSet<CommitId>, Error> {
        let mut gone = BTreeSet::new();
        let mut open = BTreeSet::new();
        for id in wanted.difference(tips) {
            if !spend(budget, 1) {
                break;
            }
            match self.get(*id) {
                Ok(node) => {
                    open.insert((node.generation, *id));
                }
                Err(Error::UnknownCommit(_)) => {
                    gone.insert(*id);
                }
                Err(error) => return Err(error),
            }
        }
        if open.is_empty() || !spend(budget, tips.len()) {
            return Ok(gone);
        }
        let mut frontier = BTreeMap::new();
        for tip in tips {
            let node = self.get(*tip)?;
            frontier.insert((node.generation, *tip), node);
        }
        let mut undecided = None;
        while let Some((&(oldest, _), ((generation, id), node))) =
            open.first().zip(frontier.pop_last())
        {
            if generation < oldest {
                break;
            }
            open.remove(&(generation, id));
            if !spend(budget, node.parents.len()) {
                undecided = Some(generation);
                break;
            }
            for parent in &node.parents {
                let node = self.get(*parent)?;
                frontier.insert((node.generation, *parent), node);
            }
        }
        let passed = |generation| undecided.is_none_or(|newest| generation > newest);
        gone.extend(
            open.into_iter()
                .filter_map(|(generation, id)| passed(generation).then_some(id)),
        );
        Ok(gone)
    }
}
